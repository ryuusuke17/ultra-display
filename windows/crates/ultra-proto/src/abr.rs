use crate::packet::FeedbackTelemetry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTransportKind {
    UsbAdb,
    UsbTether,
    Hotspot,
    WifiLan,
}

/// Delay-gradient adaptive bitrate and FEC parity controller.
/// Detects Wi-Fi queue growth (`ΔOWD > +4 ms`) *before* packet drops occur.
#[derive(Debug, Clone)]
pub struct DelayGradientAbr {
    pub current_bitrate_bps: u32,
    pub min_bitrate_bps: u32,
    pub max_bitrate_bps: u32,
    pub parity_percent: u8,
    pub transport: LinkTransportKind,
    baseline_owd_us: Option<i64>,
    prev_owd_us: Option<i64>,
    smoothed_grad_us: f64,
    clean_streak_ticks: u32,
    /// Lowest one-way delay seen in the current baseline window.
    window_min_owd_us: Option<i64>,
    window_ticks: u32,
}

/// Feedback ticks (50 ms each) per baseline window: the delay baseline is re-learned every 10 s,
/// so slow PC/tablet clock drift can't look like a permanently growing queue.
const BASELINE_WINDOW_TICKS: u32 = 200;

/// Wi-Fi sessions start at this share of the maximum and ramp up while the link stays clean,
/// instead of flooding a shared Wi-Fi channel at full rate from the first frame.
const WIFI_START_PERCENT: u64 = 60;

impl DelayGradientAbr {
    pub fn new(max_bitrate_bps: u32, transport: LinkTransportKind) -> Self {
        let initial_parity = match transport {
            LinkTransportKind::UsbAdb | LinkTransportKind::UsbTether => 0,
            LinkTransportKind::Hotspot | LinkTransportKind::WifiLan => 15,
        };
        let min_bps = 4_000_000.min(max_bitrate_bps);
        let start_bps = match transport {
            LinkTransportKind::UsbAdb | LinkTransportKind::UsbTether => max_bitrate_bps,
            LinkTransportKind::Hotspot | LinkTransportKind::WifiLan => {
                (max_bitrate_bps as u64 * WIFI_START_PERCENT / 100) as u32
            }
        };
        Self {
            current_bitrate_bps: start_bps.clamp(min_bps, max_bitrate_bps.max(min_bps)),
            min_bitrate_bps: min_bps,
            max_bitrate_bps: max_bitrate_bps.max(min_bps),
            parity_percent: initial_parity,
            transport,
            baseline_owd_us: None,
            prev_owd_us: None,
            smoothed_grad_us: 0.0,
            clean_streak_ticks: 0,
            window_min_owd_us: None,
            window_ticks: 0,
        }
    }

    pub fn set_max_bitrate(&mut self, max_bitrate_bps: u32) {
        self.max_bitrate_bps = max_bitrate_bps.max(self.min_bitrate_bps);
        self.current_bitrate_bps = self.current_bitrate_bps.min(self.max_bitrate_bps);
    }

    /// Consumes a 50 ms feedback packet and returns `(new_bitrate_bps, parity_percent)`.
    pub fn on_feedback(&mut self, fb: &FeedbackTelemetry) -> (u32, u8) {
        let raw_owd = fb.last_frame_recv_us as i64 - fb.last_frame_send_us as i64;
        self.window_min_owd_us = Some(self.window_min_owd_us.map_or(raw_owd, |m| m.min(raw_owd)));
        self.window_ticks += 1;
        if self.window_ticks >= BASELINE_WINDOW_TICKS {
            // Re-learn the baseline from the last window (tracks clock drift in either direction).
            self.baseline_owd_us = self.window_min_owd_us;
            self.window_min_owd_us = None;
            self.window_ticks = 0;
        }
        let base = match self.baseline_owd_us {
            Some(b) => {
                let nb = b.min(raw_owd);
                self.baseline_owd_us = Some(nb);
                nb
            }
            None => {
                self.baseline_owd_us = Some(raw_owd);
                raw_owd
            }
        };
        let queue_delay_us = raw_owd - base;
        let delta_owd = match self.prev_owd_us {
            Some(prev) => (raw_owd - prev) as f64,
            None => 0.0,
        };
        self.prev_owd_us = Some(raw_owd);
        self.smoothed_grad_us = self.smoothed_grad_us * 0.7 + delta_owd * 0.3;

        let congested = queue_delay_us > 4_000 || self.smoothed_grad_us > 2_500.0 || fb.loss_permille > 20;
        if congested {
            self.clean_streak_ticks = 0;
            let reduced = ((self.current_bitrate_bps as f64) * 0.85) as u32;
            self.current_bitrate_bps = reduced.max(self.min_bitrate_bps);
        } else if fb.loss_permille == 0 && queue_delay_us < 1_500 {
            self.clean_streak_ticks += 1;
            // Additive increase (+150 kbps per 50 ms tick = +3 Mbps/sec) after 500 ms clean.
            if self.clean_streak_ticks >= 10 {
                self.current_bitrate_bps =
                    (self.current_bitrate_bps + 150_000).min(self.max_bitrate_bps);
            }
        }

        // Adapt Reed-Solomon FEC parity based on transport and rolling loss.
        self.parity_percent = match self.transport {
            LinkTransportKind::UsbAdb => 0,
            LinkTransportKind::UsbTether => {
                if fb.loss_permille > 0 {
                    10
                } else {
                    0
                }
            }
            LinkTransportKind::Hotspot | LinkTransportKind::WifiLan => {
                if fb.loss_permille >= 80 {
                    25
                } else if fb.loss_permille >= 30 {
                    18
                } else if fb.loss_permille >= 5 {
                    12
                } else if self.clean_streak_ticks > 40 {
                    5
                } else {
                    10
                }
            }
        };

        (self.current_bitrate_bps, self.parity_percent)
    }
}

/// Computes micro-pacing `(interval_us_per_burst, burst_size)` for sending a multi-shard video frame.
/// Keeps Wi-Fi router queues un-bursted while allowing USB ADB / small frames to flush immediately.
pub fn compute_pacing_schedule_us(shard_count: usize, fps: u32, is_usb_adb: bool) -> (u32, usize) {
    if is_usb_adb || shard_count <= 2 {
        return (0, shard_count.max(1));
    }
    let burst_size = 2usize;
    let bursts = shard_count.div_ceil(burst_size).saturating_sub(1);
    if bursts == 0 {
        return (0, shard_count);
    }
    let frame_budget_max = if shard_count > 200 {
        12_000u32
    } else if shard_count > 40 {
        // Spread large IDR keyframe bursts over up to 8 ms so Wi-Fi routers do not drop tail packets.
        8_000u32
    } else {
        (1_000_000u32 / fps.max(30) / 3).min(2_500)
    };
    let per_shard_us = if shard_count > 40 { 45u32 } else { 60u32 };
    let total_window_us = (shard_count as u32 * per_shard_us).clamp(400, frame_budget_max.max(400));
    let interval_us = (total_window_us / bursts as u32).max(1);
    (interval_us, burst_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abr_cuts_bitrate_on_owd_spike_and_recovers() {
        let mut abr = DelayGradientAbr::new(40_000_000, LinkTransportKind::WifiLan);
        // Baseline OWD = 2000 us
        let (bps, parity) = abr.on_feedback(&FeedbackTelemetry {
            last_frame_id: 1,
            last_frame_send_us: 100_000,
            last_frame_recv_us: 102_000,
            loss_permille: 0,
            fec_recovered: 0,
            decode_us: 3000,
            request_idr: false,
        });
        // Wi-Fi starts below the cap and ramps up.
        assert_eq!(bps, 24_000_000);
        assert_eq!(parity, 10);

        // +7 ms queuing spike before any packet loss!
        let (bps_after_spike, _) = abr.on_feedback(&FeedbackTelemetry {
            last_frame_id: 2,
            last_frame_send_us: 150_000,
            last_frame_recv_us: 159_000,
            loss_permille: 0,
            fec_recovered: 0,
            decode_us: 3000,
            request_idr: false,
        });
        assert_eq!(bps_after_spike, 20_400_000);

        // 20 clean ticks should ramp bitrate back up
        let mut last = bps_after_spike;
        for i in 0..20u64 {
            let (b, _) = abr.on_feedback(&FeedbackTelemetry {
                last_frame_id: 3 + i as u32,
                last_frame_send_us: 200_000 + i * 50_000,
                last_frame_recv_us: 202_000 + i * 50_000,
                loss_permille: 0,
                fec_recovered: 0,
                decode_us: 3000,
                request_idr: false,
            });
            last = b;
        }
        assert!(last > bps_after_spike);
    }

    #[test]
    fn usb_starts_at_full_rate() {
        let abr = DelayGradientAbr::new(40_000_000, LinkTransportKind::UsbAdb);
        assert_eq!(abr.current_bitrate_bps, 40_000_000);
    }

    #[test]
    fn clock_drift_does_not_pin_bitrate_at_floor() {
        let mut abr = DelayGradientAbr::new(40_000_000, LinkTransportKind::WifiLan);
        // The tablet's clock runs 100 ppm fast (5 us per 50 ms tick): after 10 minutes the
        // measured delay is 60 ms above the first sample. A never-reset baseline sees that as
        // a 60 ms queue and keeps cutting the bitrate.
        let mut last = 0;
        for i in 0..12_000u64 {
            let drift = i * 5;
            let (b, _) = abr.on_feedback(&FeedbackTelemetry {
                last_frame_id: i as u32,
                last_frame_send_us: i * 50_000,
                last_frame_recv_us: i * 50_000 + 2_000 + drift,
                loss_permille: 0,
                fec_recovered: 0,
                decode_us: 3000,
                request_idr: false,
            });
            last = b;
        }
        assert!(last > 30_000_000, "bitrate collapsed to {last}");
    }

    #[test]
    fn pacing_schedule_bounds_wifi_and_bypasses_usb() {
        assert_eq!(compute_pacing_schedule_us(20, 120, true), (0, 20));
        assert_eq!(compute_pacing_schedule_us(2, 120, false), (0, 2));
        let (gap, burst) = compute_pacing_schedule_us(20, 120, false);
        assert_eq!(burst, 2);
        assert!(gap > 0 && gap <= 300);
    }
}
