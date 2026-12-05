import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val releaseKeyPropsFile = rootProject.file("keystore/release.properties")
val releaseKeyProps = Properties().apply {
    if (releaseKeyPropsFile.exists()) {
        releaseKeyPropsFile.inputStream().use { load(it) }
    }
}

android {
    namespace = "com.ultradisplay.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.ultradisplay.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        val storePath = releaseKeyProps.getProperty("storeFile")
            ?: System.getenv("ULTRA_KEYSTORE_PATH")
        if (!storePath.isNullOrBlank()) {
            val resolvedFile = rootProject.file(storePath)
            if (resolvedFile.exists()) {
                create("release") {
                    storeFile = resolvedFile
                    storePassword = releaseKeyProps.getProperty("storePassword")
                        ?: System.getenv("ULTRA_KEYSTORE_PASS")
                        ?: ""
                    keyAlias = releaseKeyProps.getProperty("keyAlias")
                        ?: System.getenv("ULTRA_KEY_ALIAS")
                        ?: "ultradisplay"
                    keyPassword = releaseKeyProps.getProperty("keyPassword")
                        ?: System.getenv("ULTRA_KEY_PASS")
                        ?: storePassword
                }
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
                ?: signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
    }
    lint {
        checkReleaseBuilds = false
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")

    testImplementation("junit:junit:4.13.2")
}
