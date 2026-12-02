plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.yunexal.mobile"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.yunexal.mobile"
        minSdk = 26
        targetSdk = 35
        versionCode = 60
        versionName = System.getenv("YUNEXAL_VERSION") ?: "0.6.0-beta.1"
    }

    buildFeatures {
        buildConfig = true
    }

    val keystorePath = System.getenv("YUNEXAL_KEYSTORE")
    val keystorePass = System.getenv("YUNEXAL_KEYSTORE_PASS")
    val keyAliasName = System.getenv("YUNEXAL_KEY_ALIAS")
    val keyPass = System.getenv("YUNEXAL_KEY_PASS")
    val hasReleaseKeystore = !keystorePath.isNullOrBlank() &&
        file(keystorePath).exists() &&
        !keystorePass.isNullOrBlank() &&
        !keyAliasName.isNullOrBlank() &&
        !keyPass.isNullOrBlank()

    signingConfigs {
        if (hasReleaseKeystore) {
            create("release") {
                storeFile = file(keystorePath!!)
                storePassword = keystorePass
                keyAlias = keyAliasName
                keyPassword = keyPass
                enableV1Signing = true
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            signingConfig = if (hasReleaseKeystore) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.webkit:webkit:1.12.1")
}
