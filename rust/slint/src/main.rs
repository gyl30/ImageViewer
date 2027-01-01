#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

mod backend;

slint::slint! {
    export { Screen, Tile, Entry, Colors, Prompt, Shortcut, Response } from "viewer.slint";
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    backend::run()
}
