#[macro_use(tr_static)]
extern crate dotdir_i18n;
dotdir_i18n::catalog!("ru", "zh-CN");

include!("../../viewer_main.rs");
use rusqlite::{
    Connection, OpenFlags,
    types::{Value as Sql, ValueRef},
};
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn cell(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => json!(null),
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) if f.is_finite() => json!(f),
        ValueRef::Real(f) => json!({"label":f.to_string()}),
        ValueRef::Text(t) => match std::str::from_utf8(t) {
            Ok(s) if s.len() <= 4096 && !s.contains(['\n', '\r', '\0']) => json!(s),
            _ => json!({"label":String::from_utf8_lossy(&t[..t.len().min(128)]).to_string()+"…"}),
        },
        ValueRef::Blob(b) => json!({"label":format!("BLOB · {} bytes",b.len())}),
    }
}
fn view(path: &Path, page: usize, r: &Value) -> Result<Value> {
    let edit = &r["edit"];
    let flags = if edit.is_null() {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let mut db = Connection::open_with_flags(path, flags)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;")?;
    db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, 32 << 20);
    let tables=db.prepare("SELECT name FROM pragma_table_list WHERE schema='main' AND type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY name COLLATE NOCASE")?.query_map([],|row|row.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if tables.is_empty() {
        ensure!(edit.is_null(), "Table no longer exists");
        return Ok(json!({"title":tr_static!("main-view-no-tables-or-views")}));
    }
    let name = r["table"].as_str().unwrap_or(&tables[0]);
    ensure!(tables.iter().any(|t| t == name), "Table no longer exists");
    let table = format!("main.{}", quote(name));
    let columns = db
        .prepare(&format!("SELECT * FROM {table} LIMIT 0"))?
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let ordinary: bool = db.query_row(
        "SELECT type='table' AND wr=0 FROM pragma_table_list WHERE schema='main' AND name=?",
        [name],
        |r| r.get(0),
    )?;
    let key = ["rowid", "_rowid_", "oid"]
        .into_iter()
        .find(|k| ordinary && !columns.iter().any(|c| c.eq_ignore_ascii_case(k)));
    let order = key.map(|k| format!("ORDER BY {k}")).unwrap_or_default();
    if !edit.is_null() {
        let key = key.context("This table is read-only")?;
        let col = edit["column"]
            .as_str()
            .filter(|c| columns.iter().any(|n| n == c))
            .context("Unknown column")?;
        let id = edit["id"].as_i64().context("Missing row id")?;
        let text = edit["value"].as_str().context("Missing value")?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old = tx.query_row(
            &format!("SELECT {} FROM {table} WHERE {key}=?", quote(col)),
            [id],
            |row| row.get::<_, Sql>(0),
        )?;
        ensure!(
            cell(ValueRef::from(&old)) == edit["old"],
            "Cell changed outside DotDir. Refresh before editing."
        );
        let value = match old {
            Sql::Integer(_) => Sql::Integer(text.parse()?),
            Sql::Real(_) => {
                let f: f64 = text.parse()?;
                ensure!(f.is_finite(), "Expected a finite number");
                Sql::Real(f)
            }
            Sql::Text(_) | Sql::Null => Sql::Text(text.into()),
            Sql::Blob(_) => anyhow::bail!("Binary cells are read-only"),
        };
        ensure!(
            tx.execute(
                &format!("UPDATE {table} SET {}=? WHERE {key}=?", quote(col)),
                rusqlite::params![value, id]
            )? == 1,
            "Update did not affect exactly one row"
        );
        tx.commit()?;
    }
    let mut stmt = db.prepare(&format!(
        "SELECT {},* FROM {table} {order} LIMIT 51 OFFSET ?",
        key.unwrap_or("NULL")
    ))?;
    let mut cursor = stmt.query([page.checked_mul(50).context("Invalid offset")?])?;
    let mut rows = vec![];
    let mut more = false;
    let mut size = 0;
    while let Some(row) = cursor.next()? {
        if rows.len() == 50 {
            more = true;
            break;
        }
        let values = (1..=columns.len())
            .map(|i| row.get_ref(i).map(cell))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let row = json!({"id":row.get::<_,Option<i64>>(0)?,"cells":values});
        size += serde_json::to_vec(&row)?.len();
        ensure!(size < 12 << 20, "Page exceeds 12 MiB");
        rows.push(row);
    }
    Ok(
        json!({"title":format!("Page {} · {} rows",page+1,rows.len()),"tables":tables,"table":name,"columns":columns,"rows":rows,"more":more}),
    )
}

#[test]
fn edits_detect_conflicts_and_preserve_blobs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("test.db");
    Connection::open(&p)?.execute_batch("CREATE TABLE t(name TEXT, data BLOB); INSERT INTO t VALUES ('old',x'01'); CREATE VIEW v AS SELECT * FROM t;")?;
    let req = json!({"table":"t","edit":{"id":1,"column":"name","old":"old","value":"new"}});
    let result = view(&p, 0, &req)?;
    assert_eq!(result["rows"][0]["cells"][0], "new");
    assert_eq!(result["rows"][0]["cells"][1]["label"], "BLOB · 1 bytes");
    assert!(view(&p, 0, &req).is_err());
    assert!(view(&p, 0, &json!({"table":"v"}))?["rows"][0]["id"].is_null());
    Ok(())
}
