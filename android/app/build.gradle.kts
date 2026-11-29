import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val syncAmorikAssets by tasks.registering {
    val frontendSrc = file("../../frontend")
    val assetsRoot = file("src/main/assets")

    inputs.dir(frontendSrc)
    outputs.dir(assetsRoot)

    doLast {
        val feOut = File(assetsRoot, "frontend")
        feOut.deleteRecursively()
        frontendSrc.copyRecursively(feOut, overwrite = true)

        // Clean APK build without baking personal seed playlists
        File(assetsRoot, "seed").deleteRecursively()
    }
}

tasks.named("preBuild") {
    dependsOn(syncAmorikAssets)
}

android {
    namespace = "com.amorikfm.app"
    compileSdk = 34
    buildToolsVersion = "34.0.0"

    defaultConfig {
        applicationId = "com.amorikfm.app"
        minSdk = 26
        targetSdk = 34
        versionCode = 18
        versionName = "2.2.0"
        multiDexEnabled = true
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
    }

    val ksPropsFile = rootProject.file("keystore.properties")
    val ksProps = Properties().apply {
        if (ksPropsFile.isFile) {
            ksPropsFile.inputStream().use { load(it) }
        }
    }
    val envKsPath = System.getenv("AMORIK_KEYSTORE_PATH")?.takeIf { it.isNotBlank() }
    val propKsPath = ksProps.getProperty("storeFile")?.takeIf { it.isNotBlank() }
    val ksFile = when {
        envKsPath != null -> File(envKsPath)
        propKsPath != null -> rootProject.file(propKsPath)
        else -> null
    }?.takeIf { it.isFile }
    val ksStorePass = System.getenv("AMORIK_KEYSTORE_PASSWORD") ?: ksProps.getProperty("storePassword")
    val ksAlias = System.getenv("AMORIK_KEY_ALIAS") ?: ksProps.getProperty("keyAlias")
    val ksKeyPass = System.getenv("AMORIK_KEY_PASSWORD") ?: ksProps.getProperty("keyPassword") ?: ksStorePass
    val hasReleaseSigning = ksFile != null && !ksStorePass.isNullOrBlank() && !ksAlias.isNullOrBlank() && !ksKeyPass.isNullOrBlank()

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = ksFile
                storePassword = ksStorePass
                keyAlias = ksAlias
                keyPassword = ksKeyPass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        debug {
            isMinifyEnabled = false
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
        resources {
            excludes += setOf(
                "META-INF/INDEX.LIST",
                "META-INF/DEPENDENCIES",
                "META-INF/LICENSE*",
                "META-INF/NOTICE*"
            )
        }
    }
}

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs_nio:2.0.4")
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.webkit:webkit:1.11.0")
    implementation("androidx.media:media:1.7.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("com.github.TeamNewPipe:NewPipeExtractor:v0.27.1")
    implementation("com.antonkarpenko:ffmpeg-kit-audio:2.3.0")
    implementation("com.google.zxing:core:3.5.3")
}
