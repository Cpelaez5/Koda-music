import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun readCargoVersion(): String {
    val cargoToml = File(rootDir.parentFile, "Cargo.toml").readText(Charsets.UTF_8)
    val match = Regex("""(?m)^version\s*=\s*"([^"]+)"""").find(cargoToml)
        ?: error("No se pudo leer version de Cargo.toml")
    return match.groupValues[1]
}

fun semverCode(version: String): Int {
    val core = version.substringBefore('-').split('.')
    val major = core.getOrNull(0)?.toIntOrNull() ?: 0
    val minor = core.getOrNull(1)?.toIntOrNull() ?: 1
    val patch = core.getOrNull(2)?.toIntOrNull() ?: 0
    return major * 10000 + minor * 100 + patch
}

val kodaVersion = readCargoVersion()

android {
    namespace = "com.koda.player"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.koda.player"
        minSdk = 26
        targetSdk = 35
        versionCode = semverCode(kodaVersion)
        versionName = kodaVersion

        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    sourceSets["main"].jniLibs.srcDirs("src/main/jniLibs")

    val keystorePath = System.getenv("ANDROID_KEYSTORE_PATH")
    val keystorePass = System.getenv("ANDROID_KEYSTORE_PASSWORD")
    val keyAliasName = System.getenv("ANDROID_KEY_ALIAS")
    val keyPass = System.getenv("ANDROID_KEY_PASSWORD")

    signingConfigs {
        if (!keystorePath.isNullOrBlank() && File(keystorePath).isFile) {
            create("release") {
                storeFile = File(keystorePath)
                storePassword = keystorePass ?: ""
                keyAlias = keyAliasName ?: ""
                keyPassword = keyPass ?: ""
            }
        }
    }

    buildTypes {
        // Test builds install as a separate app ("Koda (prueba)", com.koda.player.debug): they are
        // signed with the local debug key, so they could never update the real Koda (signed with
        // the release key) and must not replace it or its data.
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            manifestPlaceholders["appLabel"] = "Koda (prueba)"
        }
        release {
            manifestPlaceholders["appLabel"] = "Koda"
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs_nio:2.1.4")
    implementation("org.videolan.android:libvlc-all:3.6.0")
    implementation("com.github.TeamNewPipe:NewPipeExtractor:v0.27.1")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.media:media:1.7.0")
    // Reads invitation QR codes (Apache 2.0, works without Google services).
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
