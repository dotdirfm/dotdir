mod server;
fn main() -> anyhow::Result<()> {
    server::serve()
}
