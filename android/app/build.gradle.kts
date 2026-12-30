import java.time.Instant

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The Rust core is built from this repository's crates for each ABI the
// app carries, and its Kotlin bindings are written from the library built.
val repository: File = rootDir.parentFile
val abis: List<String> =
    (findProperty("tsumugi.abis") as String? ?: "arm64-v8a,x86_64").split(",").map(String::trim)
val triples = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "armeabi-v7a" to "armv7-linux-androideabi",
    "x86_64" to "x86_64-linux-android",
    "x86" to "i686-linux-android",
)
val profile: String = findProperty("tsumugi.profile") as String? ?: "release"
val rustLibs = layout.buildDirectory.dir("rust/jniLibs")
val tailcatLibs = layout.buildDirectory.dir("tailcat/jniLibs")
val bindings = layout.buildDirectory.dir("generated/uniffi")

// Distribution builds all use the install base's original key. Without
// one, Gradle's debug key serves local builds and CI at version code 1.
val updateKeystore = providers.environmentVariable("TSUMUGI_ANDROID_KEYSTORE").orNull?.let(::File)
val requestedVersion = providers.gradleProperty("tsumugi.versionCode").orNull
require(updateKeystore != null || requestedVersion == null) {
    "tsumugi.versionCode requires TSUMUGI_ANDROID_KEYSTORE"
}
val appVersion = if (updateKeystore == null) {
    1
} else {
    require(updateKeystore.isAbsolute && updateKeystore.isFile) {
        "TSUMUGI_ANDROID_KEYSTORE must point to an existing keystore by absolute path"
    }
    val code = if (requestedVersion == null) {
        Instant.now().epochSecond - 1_767_225_600L // 2026-01-01 UTC
    } else {
        requireNotNull(requestedVersion.toLongOrNull()) { "tsumugi.versionCode must be an integer" }
    }
    require(code in 2..2_100_000_000L) { "Android update version code is outside the supported range" }
    code.toInt()
}

android {
    namespace = "io.github.aikawa9376.tsumugi.android"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "io.github.aikawa9376.tsumugi.android"
        minSdk = 29
        targetSdk = 37
        versionCode = appVersion
        versionName = "0.1.0"
        // Only the ABIs the Rust core is built for, of JNA's too.
        ndk {
            abiFilters += abis
        }
    }

    val updateSigning = updateKeystore?.let { keystore ->
        signingConfigs.create("update") {
            storeFile = keystore
            storePassword = providers.environmentVariable("TSUMUGI_ANDROID_STORE_PASSWORD").orNull
                ?: error("TSUMUGI_ANDROID_STORE_PASSWORD is required for distribution builds")
            keyAlias = providers.environmentVariable("TSUMUGI_ANDROID_KEY_ALIAS").getOrElse("androiddebugkey")
            keyPassword = providers.environmentVariable("TSUMUGI_ANDROID_KEY_PASSWORD").orNull ?: storePassword
        }
    }
    buildTypes {
        debug {
            if (updateSigning != null) {
                signingConfig = updateSigning
                // What devices install from. Android runs a debuggable app without most of its
                // optimisation, which Compose feels on every screen.
                isDebuggable = false
            }
        }
        release {
            isMinifyEnabled = false
            if (updateSigning != null) signingConfig = updateSigning
        }
    }

    buildFeatures {
        compose = true
    }

    sourceSets {
        getByName("main") {
            jniLibs.directories.add(rustLibs.get().asFile.path)
            jniLibs.directories.add(tailcatLibs.get().asFile.path)
            kotlin.directories.add(bindings.get().asFile.path)
        }
    }
}

/**
 * Packs into the APK the profile Android compiles the app from at install, which only counts when it is handed over
 * beside the APK. The updater reads it back out, so an update needs no second file. An APK's own `baseline.prof`
 * cannot stand in for it: that one is in an older format, and is compiled from only when the device idles.
 */
abstract class PackCompileProfile : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val profiles: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun pack() {
        // Of the two written, 0 is the one for Android 12 and later.
        val profile = profiles.asFileTree.matching { include("0/.dm") }.singleFile
        profile.copyTo(output.get().file("update/base.dm").asFile, overwrite = true)
    }
}

// Share the desktop rasterizer, with a smaller canvas budget on phones.
abstract class DiagramPage : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val script: RegularFileProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun pack() {
        val target = output.get().file("diagrams/page.js").asFile
        target.parentFile.mkdirs()
        val js = script.get().asFile.readText()
        val render = "state.mermaid.render(req.source, {"
        val insert = "stage.replaceChildren(svg);"
        check(render in js && insert in js && "const limit = 4096;" in js)
        // Arto uses Pele, which lacks Mermaid.js's security switch. Enforce the
        // restriction before importing any drawing into the live document too.
        target.writeText(
            js.replace("const limit = 4096;", "const limit = 2048;")
                .replace(render, "$render securityLevel: 'strict',")
                .replace(insert, """
                    if (svg.querySelector('script,iframe,object,embed')) throw Error('Unsafe diagram');
                    for (const node of [svg, ...svg.querySelectorAll('*')]) {
                      for (const attr of [...node.attributes]) {
                        if (/^on/i.test(attr.name) || (attr.localName === 'href' && !attr.value.startsWith('#')))
                          node.removeAttribute(attr.name);
                      }
                    }
                    $insert
                """.trimIndent()),
        )
    }
}

androidComponents {
    onVariants { variant ->
        val page = tasks.register<DiagramPage>("pack${variant.name.replaceFirstChar(Char::uppercase)}DiagramPage") {
            script.set(repository.resolve("crates/window-egui/src/diagrams/page.js"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(page, DiagramPage::output)
        // Android does not compile a debuggable app, and none is written for one.
        if (variant.debuggable) return@onVariants
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val pack = tasks.register<PackCompileProfile>("pack${name}CompileProfile") {
            profiles.from(tasks.named("compile${name}ArtProfile"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(pack, PackCompileProfile::output)
    }
}

val tailcatBuild = tasks.register<Exec>("tailcatBuild") {
    description = "Builds the private Tailcat bridge for each ABI."
    val tailcat = rootDir.resolve("tailcat")
    workingDir = tailcat
    val ndk = androidComponents.sdkComponents.ndkDirectory
    inputs.files(fileTree(tailcat) {
        include("**/*.go", "go.mod", "go.sum", "build.sh")
    })
    inputs.property("abis", abis)
    inputs.property("ndkVersion", requireNotNull(android.ndkVersion))
    inputs.property("goEnvironment", providers.exec {
        workingDir = tailcat
        commandLine(
            "go", "env", "GOVERSION", "GOFLAGS", "GOEXPERIMENT",
            "CGO_CFLAGS", "CGO_CPPFLAGS", "CGO_CXXFLAGS", "CGO_LDFLAGS",
        )
    }.standardOutput.asText)
    // Host go env can omit tuning flags for other architectures.
    listOf("GOARM", "GOARM64", "GO386", "GOAMD64").forEach { flag ->
        inputs.property(flag, providers.environmentVariable(flag).orElse(""))
    }
    outputs.dir(tailcatLibs)
    doFirst {
        val output = tailcatLibs.get().asFile
        delete(output)
        commandLine(listOf("sh", "build.sh", ndk.get().asFile.path, output.path) + abis)
    }
}

val cargoBuild = tasks.register<Exec>("cargoBuild") {
    description = "Builds the Rust core for each ABI the app carries."
    workingDir = repository
    val ndk = androidComponents.sdkComponents.ndkDirectory
    doFirst {
        // Older builds put Tailcat here too. cargo-ndk leaves unrequested ABIs behind.
        rustLibs.get().asFile.listFiles()?.filter { it.isDirectory }?.forEach { dir ->
            if (dir.name in abis) delete(dir.resolve("libtailcat.so")) else delete(dir)
        }
        environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
    }
    val args = mutableListOf("cargo", "ndk")
    abis.forEach { args += listOf("-t", it) }
    args += listOf("-o", rustLibs.get().asFile.path, "build", "-p", "tsumugi-mobile")
    if (profile == "release") args += "--release"
    commandLine(args)
    // Cargo knows what changed; it is asked every build.
    outputs.upToDateWhen { false }
}

val uniffiBindings = tasks.register<Exec>("uniffiBindings") {
    description = "Writes the Kotlin bindings of the Rust core."
    dependsOn(cargoBuild)
    workingDir = repository
    val triple = triples.getValue(abis.first())
    val library = repository.resolve("target/$triple/${if (profile == "release") "release" else "debug"}/libtsumugi_mobile.so")
    inputs.file(library)
    inputs.file(repository.resolve("crates/mobile/uniffi.toml"))
    inputs.file(repository.resolve("crates/mobile/src/bin/uniffi-bindgen.rs"))
    inputs.file(repository.resolve("Cargo.lock"))
    outputs.dir(bindings)
    commandLine(
        "cargo", "run", "--quiet", "-p", "tsumugi-mobile", "--features", "bindgen",
        "--bin", "uniffi-bindgen", "--", "generate",
        "--library", library.path,
        "--language", "kotlin",
        "--no-format",
        "--out-dir", bindings.get().asFile.path,
    )
    doFirst { delete(bindings) }
}

tasks.named("preBuild") {
    dependsOn(uniffiBindings, tailcatBuild)
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.coroutines.android)
    implementation("${libs.jna.get()}@aar")

    testImplementation(libs.junit)
    androidTestImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
}
