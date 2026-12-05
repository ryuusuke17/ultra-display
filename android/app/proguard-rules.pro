# Ultra Display ProGuard / R8 keep rules
# Keep pure-Kotlin protocol and JNI/MediaCodec callbacks intact if minification is later enabled.
-keep class com.ultradisplay.app.protocol.** { *; }
-keep class com.ultradisplay.app.transport.** { *; }
-keep class com.ultradisplay.app.input.** { *; }
