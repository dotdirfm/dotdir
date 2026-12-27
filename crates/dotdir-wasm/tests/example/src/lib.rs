wit_bindgen::generate!();
use dotdir::extension::host;
use exports::dotdir::extension::actions::{Guest, Server};

struct Example;
impl Guest for Example {
    fn run(command: String) -> Result<String, String> {
        match command.as_str() {
            "greet" => Ok(host::setting("example.greeting").unwrap_or_else(|| "Hello".into())),
            "trap" => core::arch::wasm32::unreachable(),
            "spin" => loop {
                std::hint::spin_loop()
            },
            _ => Err("Unknown command".into()),
        }
    }

    fn language_server(id: String) -> Result<Server, String> {
        Ok(Server {
            command: host::which(&id).ok_or("Missing server")?,
            args: vec!["--stdio".into()],
            initialization_options: None,
        })
    }
}
export!(Example);
