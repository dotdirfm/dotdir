use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

mod server;
fn main() -> anyhow::Result<()> {
    server::serve()
}
