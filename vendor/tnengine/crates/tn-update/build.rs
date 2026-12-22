//! Фиксирует целевую платформу приложения для точного выбора файла релиза.
fn main() {
    println!(
        "cargo:rustc-env=TN_UPDATE_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
}
