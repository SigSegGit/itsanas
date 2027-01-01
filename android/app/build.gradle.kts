import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The release key, if this machine has one.
//
// `android/keystore.properties` is git-ignored and names a keystore that is
// also git-ignored. Nicolas generates and holds both; nothing in this
// repository, and no agent, ever sees them. Losing that file means losing the
// ability to update the application on Play for ever -- Google will not
// re-key a listing -- so it is backed up like the 24 words are.
val releaseKey = Properties().apply {
    val file = rootProject.file("keystore.properties")
    if (file.exists()) {
        file.inputStream().use { load(it) }
    }
}
val hasReleaseKey = releaseKey.getProperty("storeFile") != null

// The application's version is the workspace's (`Cargo.toml`), and its
// versionCode is derived from it as `itsanas_release::Version::android_code`
// derives it: MAJOR * 1_000_000 + MINOR * 1_000 + PATCH. Android installs an
// update only over a smaller code, and this said `versionCode = 1` for every
// build until 2026-10-31, so no update could ever have installed over it.
val workspaceVersion: String = rootProject.file("../Cargo.toml").readLines()
    .first { it.startsWith("version = ") }
    .substringAfter('"').substringBefore('"')
val workspaceCode: Int = workspaceVersion.split('.').map(String::toInt).let { (major, minor, patch) ->
    require(minor < 1000 && patch < 1000) { "version $workspaceVersion does not fit a versionCode" }
    major * 1_000_000 + minor * 1_000 + patch
}

android {
    namespace = "fr.ngas.itsanas"
    compileSdk = 35

    defaultConfig {
        applicationId = "fr.ngas.itsanas"

        // 26 rather than a lower number, and the reason is not fashion: below
        // Oreo there are no foreground service channels, and this application
        // is a sync service before it is anything else. It covers every phone
        // sold since 2017.
        minSdk = 26
        targetSdk = 35
        versionCode = workspaceCode
        versionName = workspaceVersion

        ndk {
            // The three the native library is built for. `arm64-v8a` is every
            // phone worth speaking of; `armeabi-v7a` is the old ones; `x86_64`
            // is the emulator, which is how this gets tested without a phone
            // in the room.
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }

        // The end-to-end protocol (src/androidTest, scripts/android-e2e.sh).
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // Whether a store installs and updates this build (`play` below).
        buildConfigField("boolean", "STORE", "false")
    }

    signingConfigs {
        if (hasReleaseKey) {
            create("release") {
                storeFile = rootProject.file(releaseKey.getProperty("storeFile"))
                storePassword = releaseKey.getProperty("storePassword")
                keyAlias = releaseKey.getProperty("keyAlias")
                keyPassword = releaseKey.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        debug {
            // Installed beside the real app, never over it: the end-to-end
            // protocol also runs on a person's own phone (scripts/android-e2e.sh),
            // and Gradle uninstalls what it tested, with its data.
            applicationIdSuffix = ".e2e"
        }
        release {
            // Not shrunk. The Kotlin here is a few hundred lines and the weight
            // is the native library, which R8 does not touch — so minification
            // would buy nothing and would need a keep rule for every JNI entry
            // point, which is exactly the sort of list that goes stale silently
            // and fails at runtime on somebody's phone.
            isMinifyEnabled = false

            // Debug-signed when there is no release key, because a build that
            // fails on a developer machine for want of a secret is a build
            // nobody runs. The trade is that "release" then means two
            // different things, so the build says which one out loud rather
            // than leaving somebody to discover it when Play rejects the
            // upload.
            //
            // `-Punsigned` leaves it unsigned: the release workflow builds it,
            // and the PC that holds the key signs it (scripts/build-apk.sh).
            signingConfig = if (hasProperty("unsigned")) {
                null
            } else if (hasReleaseKey) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        // What goes to Google Play: the release without the permissions Play
        // restricts (src/play/AndroidManifest.xml), and without what needs them.
        // A build type and not a flavour, so that no path of `release`, which
        // the signing machine builds, changes its name.
        create("play") {
            initWith(getByName("release"))
            matchingFallbacks += "release"
            buildConfigField("boolean", "STORE", "true")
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
        // BuildConfig.VERSION_NAME: the version the update check names.
        buildConfig = true
    }

    packaging {
        // The .so files are already stripped by the Rust release profile and
        // must be extractable: `System.loadLibrary` on API 26 cannot load from
        // a compressed APK entry on every device.
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2024.12.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.work:work-runtime-ktx:2.9.1")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.security:security-crypto:1.1.0-alpha06")
    // Unlocking with a fingerprint or a face (Biometric.kt).
    implementation("androidx.biometric:biometric:1.1.0")
    // biometric 1.1.0 pulls androidx.fragment 1.2, whose FragmentActivity refuses
    // the request codes Compose's file picker uses ("Can only use lower 16 bits
    // for requestCode"): tapping + crashed v0.1.14 on the owner's phone. 1.3 and
    // later route them through the activity result registry.
    implementation("androidx.fragment:fragment-ktx:1.8.5")
    debugImplementation("androidx.compose.ui:ui-tooling")

    // The end-to-end protocol: a user's taps on the page (espresso-web) and on
    // the native screens (compose ui-test). All Apache-2.0. Espresso 3.7 at
    // least: 3.6 reached Android 17's input through a hidden call it removed
    // (InputManager.getInstance), and every test failed on a real Galaxy S25.
    androidTestImplementation(platform("androidx.compose:compose-bom:2024.12.01"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
    androidTestImplementation("androidx.test.espresso:espresso-intents:3.7.0")
    androidTestImplementation("androidx.test.espresso:espresso-web:3.7.0")
    // Runs SyncWorker itself, as WorkManager would with the app closed (WorkerTest).
    androidTestImplementation("androidx.work:work-testing:2.9.1")
    // Declares the empty activity ui-test needs in the debug manifest.
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
