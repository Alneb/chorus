# JNA finds its classes, and UniFFI's structures their fields, by name.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class uniffi.chorus.** { *; }
-dontwarn java.awt.**
# Rust finds it by name (core/src/vm.rs).
-keep class org.chorus.android.Vm { *; }
