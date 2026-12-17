//! Dynamic standard library smoke test with a freestanding PE entry point.
#![no_main]

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let v: Vec<_> = (1..=16).collect();
    let message = format!("Rust std sum = {}", v.iter().sum::<u32>());
    std::fs::write("sum.txt", &message).unwrap();
    let result = std::fs::read_to_string("sum.txt").unwrap();
    std::fs::remove_file("sum.txt").unwrap();
    println!("{result}");
    std::process::exit(i32::from(result != "Rust std sum = 136"));
}
