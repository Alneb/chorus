//! Writes the Kotlin side of `core`'s interface (apps/android/build.sh runs it on the built library).
fn main() {
    uniffi::uniffi_bindgen_main();
}
