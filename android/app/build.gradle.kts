plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.bloodkite.browser"
    compileSdk = 36

    defaultConfig {
        // From before the browser was called Bloodkite. A new id would install as a second app, without
        // the tabs and bookmarks of the first.
        applicationId = "com.bloodui.browser"
        minSdk = 28
        targetSdk = 36
        versionCode = 11
        versionName = "0.1.11"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        // A public key for test builds only, so that a new test build installs over the last one.
        // A store release needs a key of its own, kept out of the repository.
        create("prototype") {
            storeFile = file("prototype.keystore")
            storePassword = "prototype"
            keyAlias = "prototype"
            keyPassword = "prototype"
        }
    }

    buildTypes {
        debug { signingConfig = signingConfigs["prototype"] }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            signingConfig = signingConfigs["prototype"]
        }
    }

    // The scripts that tell what fast mode can't handle, which the desktop app has as well.
    sourceSets["main"].assets.srcDir("../../crates/blood-engine/shared")

    // The Blood engine is a program, not a library. Android only runs programs that were installed
    // from the APK as files named lib*.so, so they must be extracted.
    packaging { jniLibs { useLegacyPackaging = true; keepDebugSymbols += "**/libblood.so" } }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    lint { abortOnError = true; disable += setOf("OldTargetApi", "GradleDependency", "AndroidGradlePluginVersion", "NewerVersionAvailable") }
}

dependencies {
    implementation("androidx.webkit:webkit:1.18.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
}
