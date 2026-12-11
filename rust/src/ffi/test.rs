use super::*;

#[test]
fn sync_elements_are_send_and_sync() {
    fn require_send_sync<T: Send + Sync>() {}
    require_send_sync::<CArray<'static, u8>>();
}

/// C++ default-constructed `string_view` and `span` values can carry null data pointers. Simulate
/// those foreign values directly; safe Rust constructors cannot create them.
#[test]
fn empty_foreign_arrays_accept_null_pointers() {
    let array: CArray<'static, u32> = CArray {
        pointer: std::ptr::null(),
        length: 0,
        _lifetime: PhantomData,
    };
    assert!(array.as_slice().is_empty());
    assert_eq!(array.iter().next(), None);

    let chars: CCharArray<'static> = CArray {
        pointer: std::ptr::null(),
        length: 0,
        _lifetime: PhantomData,
    };
    assert!(chars.as_bytes().is_empty());
    assert_eq!(chars.as_utf8(), Ok(""));
}
