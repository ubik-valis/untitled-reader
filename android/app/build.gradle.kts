// The Android app: plain Android views and the system WebView, so the app stays small and
// light. One library: OkHttp (Apache-2.0) for WebDAV sync, because HttpURLConnection can't send
// PROPFIND or MKCOL. The Rust core comes in as libreader_core.so (scripts/build-android-core.sh).
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.ubik.reader.app"
    compileSdk = 36

    defaultConfig {
        // Placeholder ID until the owner has picked and checked a name.
        applicationId = "com.ubik.untitledreader"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = (project.findProperty("versionName") as String?) ?: "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // The bundled sample book (made-up text, see samples/README.md).
    sourceSets["main"].assets.srcDir("../../samples")

    packaging {
        // 16 KB page alignment for the native library (required by Google Play).
        jniLibs.useLegacyPackaging = false
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
}
