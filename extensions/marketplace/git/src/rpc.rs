use crate::*;
use anyhow::Result;
use serde_json::{Value, to_value};
pub fn dispatch(req: Request) -> Result<Value> {
    Ok(match req {
        Request::Snapshot(p) => to_value(Snapshot::read(&p)?)?,
        Request::Menu(p) => to_value(RepositoryMenu::read(&p)?)?,
        Request::Run(p, op, branch) => to_value(op.run(&p, branch.as_deref())?)?,
        Request::Fetch(p, all) => {
            auto_fetch(&p, all)?;
            Value::Null
        }
        Request::History(p, tip, n) => to_value(recent_commits(&p, &tip, n)?)?,
        Request::Text(p, path, head, new, n) => {
            to_value(committed_text(&p, &path, head.as_deref(), new, n))?
        }
        Request::Compare(p, q) => to_value(compare(&p, &q)?)?,
        Request::Stage(p, files) => {
            stage_all(&p, &files)?;
            Value::Null
        }
        Request::Perform(p, f, a) => to_value(perform(&p, &f, a)?)?,
        Request::Commit(p, text) => {
            commit(&p, &text)?;
            Value::Null
        }
        Request::Extension(p, trusted, params) => {
            extension_request(p.as_deref(), trusted, &params)?
        }
    })
}
