// Each panel runs its own platform event loop in a child of the extension host.
// Closing the host closes stdin and tears down its windows.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    io::{self, BufRead},
    path::PathBuf,
    sync::{Arc, RwLock},
};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{WebViewBuilder, http::Response};

struct Content {
    html: String,
    roots: Vec<PathBuf>,
    scripts: bool,
}
impl Content {
    fn resource(&self, path: &str) -> Option<(String, Vec<u8>)> {
        if path == "/index.html" {
            return Some((
                "text/html; charset=utf-8".into(),
                self.html.as_bytes().to_vec(),
            ));
        }
        let url = url::Url::parse(&format!("file://{}", path.strip_prefix("/resource")?)).ok()?;
        let file = url.to_file_path().ok()?.canonicalize().ok()?;
        if !self.roots.iter().any(|root| file.starts_with(root)) || !file.is_file() {
            return None;
        }
        let mime = mime_guess::from_path(&file)
            .first_or_octet_stream()
            .to_string();
        Some((mime, std::fs::read(file).ok()?))
    }
    fn serve(&self, path: &str) -> Response<Cow<'static, [u8]>> {
        let Some((mime, bytes)) = self.resource(path) else {
            return Response::builder()
                .status(404)
                .body(Cow::Owned(vec![]))
                .unwrap();
        };
        let mut response = Response::builder()
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff");
        if !self.scripts {
            response = response.header(
                "Content-Security-Policy",
                "script-src 'none'; object-src 'none'",
            );
        }
        response.body(Cow::Owned(bytes)).unwrap()
    }
}
const BRIDGE: &str = r#"(()=>{
 let acquired=false;
 let state=JSON.parse(sessionStorage.getItem('dotdir.state')??'null');
 Object.defineProperty(window,'acquireVsCodeApi',{value:()=>{
 if(acquired)throw Error('VS Code API already acquired');
 acquired=true;
 return Object.freeze({
 postMessage(value){window.ipc.postMessage(JSON.stringify({event:'message',value}))},
 getState(){return state},
 setState(value){state=value;sessionStorage.setItem('dotdir.state',JSON.stringify(value??null));return value}
 });
 }});
})()"#;
pub fn run() -> Result<()> {
    let mut lines = io::BufReader::new(io::stdin()).lines();
    let first: Value = serde_json::from_str(
        &lines
            .next()
            .ok_or_else(|| anyhow::anyhow!("Missing panel"))??,
    )?;
    let host = first["host"].as_str().unwrap_or("");
    ensure!(
        host.len() == 32 && host.bytes().all(|c| c.is_ascii_hexdigit()),
        "Invalid panel identifier"
    );
    let url = if cfg!(windows) {
        format!("http://dotdir.{host}/index.html")
    } else {
        format!("dotdir://{host}/index.html")
    };
    let custom = first["custom"] == true;
    let scripts = first["scripts"] == true;
    let roots = serde_json::from_value::<Vec<PathBuf>>(first["roots"].clone())?
        .into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    let content = Arc::new(RwLock::new(Content {
        html: first["html"].as_str().unwrap_or("").into(),
        roots,
        scripts,
    }));
    let events = EventLoopBuilder::<Value>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(first["title"].as_str().unwrap_or("DotDir"))
        .build(&events)?;
    let resources = content.clone();
    let page = url.clone();
    let builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_custom_protocol("dotdir".into(), move |_, request| {
            resources.read().unwrap().serve(request.uri().path())
        })
        .with_navigation_handler(move |target| {
            target.split(['?', '#']).next() == Some(page.as_str())
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_on_page_load_handler(|event, _| {
            if matches!(event, wry::PageLoadEvent::Finished) {
                println!("{}", json!({"event":"ready"}))
            }
        })
        .with_url(&url);
    let builder = if scripts {
        builder
            .with_initialization_script(BRIDGE)
            .with_ipc_handler(|request| {
                if let Ok(value) = serde_json::from_str::<Value>(request.body())
                    && value["event"] == "message"
                {
                    println!("{value}")
                }
            })
    } else {
        builder.with_javascript_disabled()
    };
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().unwrap())?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window)?;
    let proxy = events.create_proxy();
    std::thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            if let Ok(value) = serde_json::from_str(&line)
                && proxy.send_event(value).is_err()
            {
                return;
            }
        }
        let _ = proxy.send_event(json!({"kind":"close"}));
    });
    let mut revision = 0u64;
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if custom { println!("{}",json!({"event":"requestClose"})); }
                else { *flow=ControlFlow::Exit; }
            }
            Event::WindowEvent { event: WindowEvent::Focused(active), .. } =>
                println!("{}",json!({"event":"focus","active":active})),
            Event::UserEvent(v) => match v["kind"].as_str() {
                Some("close") => *flow=ControlFlow::Exit,
                Some("title") => window.set_title(v["value"].as_str().unwrap_or("DotDir")),
                Some("reveal") => {
                    window.set_visible(true);
                    window.set_minimized(false);
                    if v["preserveFocus"]!=true { window.set_focus(); }
                }
                Some("html") => {
                    content.write().unwrap().html=v["value"].as_str().unwrap_or("").into();
                    revision+=1;
                    let _=webview.load_url(&format!("{url}?v={revision}"));
                }
                Some("post") if scripts => {
                    let data=serde_json::to_string(&v["value"].to_string()).unwrap();
                    let _=webview.evaluate_script(&format!("window.dispatchEvent(new MessageEvent('message',{{data:JSON.parse({data})}}))"));
                }
                _=>{}
            },
            _=>{}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confines_resources_to_canonical_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allowed");
        std::fs::create_dir(&root).unwrap();
        let outside = dir.path().join("other.js");
        std::fs::write(&outside, "outside").unwrap();
        let inside = root.join("local file.js");
        std::fs::write(&inside, "inside").unwrap();
        let content = Content {
            html: String::new(),
            roots: vec![root.canonicalize().unwrap()],
            scripts: false,
        };
        let path = |file: &std::path::Path| {
            format!(
                "/resource{}",
                url::Url::from_file_path(file).unwrap().path()
            )
        };
        assert_eq!(content.serve(&path(&inside)).status(), 200);
        assert_eq!(content.serve(&path(&outside)).status(), 404);
        #[cfg(unix)]
        {
            let link = root.join("alias");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert_eq!(content.serve(&path(&link)).status(), 404);
        }
    }
}
