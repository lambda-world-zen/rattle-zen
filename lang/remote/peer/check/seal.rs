// The sealed runner alone, so check.sh can build wrong copies of it quickly.
#[path = "sealed.rs"]
#[allow(dead_code)]
mod sealed;
fn main() {
    sealed::enter_if_asked();
    std::process::exit(64);
}
