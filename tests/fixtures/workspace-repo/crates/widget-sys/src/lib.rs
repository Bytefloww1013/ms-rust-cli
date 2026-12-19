#[repr(C)]
pub struct Pair {
    pub left: i32,
    pub right: i32,
}

#[unsafe(no_mangle)]
pub extern "C" fn widget_sum(pair: Pair) -> i32 {
    pair.left + pair.right
}

macro_rules! make_zero {
    () => {
        0
    };
}

pub async fn run_step() -> i32 {
    let value = ready().await;
    if value < 0 {
        panic!("negative value");
    }
    value
}

async fn ready() -> i32 {
    make_zero!()
}

thread_local! {
    static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub fn call_count() -> u32 {
    CALLS.with(std::cell::Cell::get)
}

#[test]
fn sums_pair() {
    assert_eq!(widget_sum(Pair { left: 1, right: 2 }), 3);
}
