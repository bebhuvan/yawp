import java.security.MessageDigest
import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.kotlin.serialization)
}

val sherpaAarFile = layout.projectDirectory.file("libs/sherpa-onnx-static-link-onnxruntime-2.0.3.aar").asFile
val expectedSherpaSha256 = "7744a3a8f08f017d59c2d8ed8d9b700345561f5abe9f4e06dc6eaef3a0b977b4"

val verifyEngineChecksum = tasks.register("verifyEngineChecksum") {
    val aar = sherpaAarFile
    val expected = expectedSherpaSha256
    inputs.file(aar).optional()
    doLast {
        if (!aar.isFile) {
            throw GradleException(
                "Missing ${aar.path}. Run android/scripts/fetch-engine first (DECISIONS.md D5, D37)."
            )
        }
        val digest = MessageDigest.getInstance("SHA-256")
        aar.inputStream().use { input ->
            val buf = ByteArray(65_536)
            while (true) {
                val read = input.read(buf)
                if (read <= 0) break
                digest.update(buf, 0, read)
            }
        }
        val actual = digest.digest().joinToString("") { "%02x".format(it) }
        if (actual != expected) {
            throw GradleException(
                "SHA-256 mismatch for ${aar.name}: expected $expected, got $actual"
            )
        }
    }
}

tasks.configureEach {
    if (name == "preBuild") {
        dependsOn(verifyEngineChecksum)
    }
}

// The release key stays out of git. Without this file a release still builds, unsigned.
val keystoreFile = rootProject.file("keystore.properties")
val keystore = Properties().apply {
    if (keystoreFile.isFile) keystoreFile.inputStream().use { load(it) }
}

fun keystoreValue(name: String): String =
    keystore.getProperty(name) ?: throw GradleException("keystore.properties has no $name")

android {
    namespace = "io.github.bebhuvan.yawp"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.bebhuvan.yawp"
        minSdk = 26
        targetSdk = 36
        versionCode = 7
        versionName = "1.2.1"
    }

    // The licences of the native code inside the app have to travel with it.
    sourceSets["main"].assets.srcDir(rootProject.file("../licenses"))

    signingConfigs {
        if (keystoreFile.isFile) {
            create("release") {
                storeFile = rootProject.file(keystoreValue("storeFile"))
                storePassword = keystoreValue("storePassword")
                keyAlias = keystoreValue("keyAlias")
                keyPassword = keystoreValue("keyPassword")
            }
        }
    }

    buildTypes {
        debug {
            ndk {
                abiFilters += listOf("arm64-v8a", "x86_64")
            }
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.findByName("release")
            ndk {
                abiFilters += listOf("arm64-v8a")
            }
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

    buildFeatures {
        compose = true
        aidl = false
        buildConfig = true
        shaders = false
    }

    packaging {
        jniLibs {
            // AGP 9 aligns uncompressed 16 KB ELF libraries natively, saving disk space on install.
            useLegacyPackaging = false
        }
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1,DEPENDENCIES}"
        }
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation(files("libs/sherpa-onnx-static-link-onnxruntime-2.0.3.aar"))

    val composeBom = platform(libs.androidx.compose.bom)
    implementation(composeBom)

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.commons.compress)

    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.material3)

    testImplementation(libs.junit)
}
