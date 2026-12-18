package android.os

// The Compose runtime brackets compositions with platform tracing, unavailable in JVM tests.
object Trace {
    @JvmStatic fun beginSection(name: String) = Unit
    @JvmStatic fun endSection() = Unit
}
