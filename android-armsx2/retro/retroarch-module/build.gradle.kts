// SPDX-License-Identifier: GPL-3.0+
// Módulo :retroarch: el frontend Android nativo de RetroArch (libretro/RetroArch,
// pkg/android) como librería dentro del APK de ARMSX2. El código fuente de RetroArch
// no se copia ni se modifica: se toma de la carpeta que indica la propiedad
// -Parmsx2.retroarchDir (build-retro.sh la descarga en el commit fijado).
plugins {
    id("com.android.library")
}

val retroarchDir: File = providers.gradleProperty("armsx2.retroarchDir").orNull?.let { file(it) }
    ?: error("Falta -Parmsx2.retroarchDir=<checkout de libretro/RetroArch> (lo pone build-retro.sh)")
val pkg = File(retroarchDir, "pkg/android")
// Carpeta con solo RetroActivityFuture.java (enlazado sin cambios por build-retro.sh). El resto
// de pkg/android/phoenix/src (DocumentsProvider, sideload) usa recursos que aquí no se incluyen.
val activityJavaDir: File = providers.gradleProperty("armsx2.retroarchJavaDir").orNull?.let { file(it) }
    ?: error("Falta -Parmsx2.retroarchJavaDir (lo pone build-retro.sh)")

android {
    namespace = "com.retroarch"
    compileSdk = 37
    ndkVersion = providers.gradleProperty("armsx2.ndkVersion").orElse("29.0.14206865").get()

    defaultConfig {
        minSdk = 26
        ndk { abiFilters.add("arm64-v8a") }
        externalNativeBuild {
            ndkBuild {
                arguments += "-j${Runtime.getRuntime().availableProcessors()}"
            }
        }
        // Lo que RetroActivityCommon lee de BuildConfig: compilación normal (no Play ni Quest).
        buildConfigField("boolean", "PLAY_STORE_BUILD", "false")
        buildConfigField("boolean", "META_QUEST_BUILD", "false")
        // ARMSX2 Release usa R8: conservar las clases que el código nativo llama por JNI.
        consumerProguardFiles("proguard-retroarch.pro")
    }

    buildFeatures { buildConfig = true }

    sourceSets {
        getByName("main") {
            manifest.srcFile("AndroidManifest.xml")
            // La actividad nativa (RetroActivityFuture + phoenix-common), el stub de Play Core
            // y el VFS SAF. Sin recursos: estas clases solo usan android.R.
            java.srcDirs(
                activityJavaDir,
                File(pkg, "phoenix-common/src"),
                File(pkg, "play-core-stub"),
                File(retroarchDir, "libretro-common/vfs/saf/src"),
            )
        }
    }

    externalNativeBuild {
        ndkBuild {
            path = File(pkg, "phoenix-common/jni/Android.mk")
        }
    }
}
