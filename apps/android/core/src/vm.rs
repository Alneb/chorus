//! cpal reads Android's audio settings through `ndk-context`, which somebody must fill in before the first
//! sound: Kotlin does, once, when the process starts.

use std::ffi::CString;
use std::io::{self, Write};
use std::sync::Once;

use jni::JNIEnv;
use jni::objects::{JClass, JObject};

static ONCE: Once = Once::new();

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
}

/// The log's lines into Android's, under `chorus`.
pub struct Logcat;

impl Write for Logcat {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        const INFO: i32 = 4;
        crate::reports::step(&String::from_utf8_lossy(bytes));
        if let Ok(text) = CString::new(bytes.trim_ascii_end()) {
            // SAFETY: both are C strings that outlive the call, which only reads them.
            unsafe { __android_log_write(INFO, c"chorus".as_ptr(), text.as_ptr()) };
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `Vm.ready(applicationContext)`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_chorus_android_Vm_ready<'l>(env: JNIEnv<'l>, _: JClass<'l>, context: JObject<'l>) {
    ONCE.call_once(|| {
        let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) else { return };
        let vm = vm.get_java_vm_pointer().cast();
        // SAFETY: the VM lives as long as the process, and so does the global reference, let go of on purpose.
        // `call_once` keeps this from running twice, which ndk-context refuses.
        unsafe { ndk_context::initialize_android_context(vm, context.as_obj().as_raw().cast()) };
        std::mem::forget(context);
    });
}
