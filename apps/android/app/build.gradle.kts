import java.util.Properties

plugins {
  id("com.android.application")
  id("org.jetbrains.kotlin.android")
  id("org.jetbrains.kotlin.plugin.compose")
}

/** The release key (docs/design/APP.md §6), written for the build by build.sh and removed after. */
val keys = rootProject.file("keystore.properties").takeIf { it.exists() }?.let { file ->
  Properties().apply { file.inputStream().use(::load) }
}

android {
  namespace = "org.chorus.android"
  compileSdk = 36
  ndkVersion = providers.gradleProperty("chorus.ndk").getOrElse("30.0.16248370")

  defaultConfig {
    // Beside the other app (org.chorus.app) until this one takes its place (docs/design/ANDROID.md).
    applicationId = "org.chorus.android"
    minSdk = 26
    targetSdk = 36
    versionName = providers.gradleProperty("chorus.version").getOrElse("0.0.0")
    versionCode = providers.gradleProperty("chorus.code").getOrElse("1").toInt()
  }

  signingConfigs {
    if (keys != null) {
      create("release") {
        storeFile = file(keys.getProperty("storeFile"))
        storePassword = keys.getProperty("password")
        keyAlias = keys.getProperty("keyAlias")
        keyPassword = keys.getProperty("password")
      }
    }
  }

  buildTypes {
    debug { applicationIdSuffix = ".debug" }
    release {
      isMinifyEnabled = true
      isShrinkResources = true
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "rules.pro")
      signingConfig = signingConfigs.findByName("release")
    }
  }

  sourceSets["main"].apply {
    // Made by build.sh from apps/android/core.
    kotlin.srcDir(rootProject.file("gen/kotlin"))
    jniLibs.srcDir(rootProject.file("gen/jniLibs"))
    // The launcher's icon, the same as the other app's (docs/design/ICON.md).
    res.srcDir(rootProject.file("../chorus/icons/android"))
  }

  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }

  buildFeatures {
    compose = true
    buildConfig = true
  }

  lint {
    warningsAsErrors = true
    abortOnError = true
    // Newer versions come with a newer SDK, all at once.
    disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    // The icons are shared with the other app, which names them its own way.
    disable += setOf("IconLauncherShape", "IconDipSize", "IconDuplicates", "MonochromeLauncherIcon", "UnusedResources", "ObsoleteSdkInt")
  }
}

kotlin { compilerOptions { jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17 } }

dependencies {
  // Authelia's login page, without the page.
  implementation(project(":authelia"))
  implementation(platform("androidx.compose:compose-bom:2026.01.01"))
  implementation("androidx.compose.ui:ui")
  implementation("androidx.compose.foundation:foundation")
  implementation("androidx.compose.material3:material3")
  implementation("androidx.activity:activity-compose:1.12.4")
  implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
  // Pictures: a memory cache and downscaling; the files come from the core.
  implementation("io.coil-kt.coil3:coil-compose:3.3.0")
  // Security keys on a login page inside the app.
  implementation("androidx.webkit:webkit:1.14.0")
  // Rows dragged to a new place in a lazy list.
  implementation("sh.calvin.reorderable:reorderable:3.0.0")
  // UniFFI's Kotlin calls the library through JNA.
  implementation("net.java.dev.jna:jna:5.18.1@aar")
  implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
  testImplementation("junit:junit:4.13.2")
}
