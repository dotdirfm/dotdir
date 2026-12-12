use anyhow::{Result, ensure};
use dotdir_provider_api::Guest;
use serde_json::json;

fn main() -> Result<()> {
    Guest::new(std::io::stdin().lock(),std::io::stdout().lock()).serve(|host,command,_,_|{
        ensure!(command=="example.insert","Unknown command");
        let doc=host.snapshot(None)?.ok_or_else(||anyhow::anyhow!("No editor"))?;
        let uri=doc.uri.as_deref().ok_or_else(||anyhow::anyhow!("No URI"))?;
        let revision=&doc.revision;
        host.status(1,Some("Inserting"),"")?;
        host.progress(json!({"kind":"begin","title":"Insert","id":1,"notification":false,"cancellable":false,"activating":false}))?;
        let result=(||->Result<_>{
            let at=json!({"line":0,"character":0});
            let edited=host.edit(uri,revision,&[json!({"start":at,"end":at,"text":"Hello "})])?;
            ensure!(edited.is_some(),"Document changed");
            host.storage(json!({"action":"update","scope":"global","key":"last","value":uri}))?;
            Ok(json!({"message":"Inserted"}))
        })();
        host.progress(json!({"kind":"end","id":1}))?;
        host.status(1,None,"")?;
        result
    })
}
