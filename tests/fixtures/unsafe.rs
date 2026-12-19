pub fn read_ptr(ptr: *const u8) -> u8 {
    // SAFETY: fixture only.
    unsafe { *ptr }
}
