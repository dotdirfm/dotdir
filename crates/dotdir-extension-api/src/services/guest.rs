//! Closed guest allowlist. The desktop router and both SDKs use these declarations.
use super::{Request, ui::GuestWindow};
use crate::access::{Permission, Permissions};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Native,
    QuickJs,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifetime {
    Call,
    Subscription,
    Progress,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Snapshot,
    OptionalSnapshot,
    ContextKeys,
    Bool,
    String,
    Base64,
    Metadata,
    Directory,
    Unit,
    NotebookAction,
    OptionalString,
}

pub enum Call {
    Window(GuestWindow),
    Host(Request),
}

pub struct Service {
    pub group: &'static str,
    pub action: &'static str,
    pub args: &'static str,
    pub signature: &'static str,
    pub permission: Permission,
    pub lifetime: Lifetime,
    pub reply: Reply,
    matches: fn(&Call) -> bool,
}

impl Service {
    pub fn supports(&self, mode: Mode) -> bool {
        self.lifetime != Lifetime::Subscription || mode == Mode::QuickJs
    }
}

pub fn authorize(
    frame: Value,
    mode: Mode,
    grants: &Permissions,
    allowed: bool,
    trusted: bool,
) -> Result<(&'static Service, Call)> {
    let action = frame["event"]["action"]
        .as_str()
        .context("Missing guest service")?;
    let spec = SERVICES
        .iter()
        .find(|spec| spec.action == action)
        .context("Unsupported guest service")?;
    spec.permission.authorize(grants, allowed, trusted)?;
    ensure!(
        spec.supports(mode),
        "Guest service requires a persistent session"
    );
    let call = if spec.group == "window" {
        let action: GuestWindow = super::decode(frame)?;
        action.validate()?;
        Call::Window(action)
    } else {
        Call::Host(super::decode_value(frame)?)
    };
    ensure!((spec.matches)(&call), "Mismatched guest service");
    Ok((spec, call))
}

macro_rules! service {
    ($group:literal, $name:literal,$variant:pat, $perm:ident, $life:ident, $reply:ident, $args:literal, $ts:literal) => {
        Service {
            group: $group,
            action: $name,
            matches: |action| matches!(action, $variant),
            permission: Permission::$perm,
            lifetime: Lifetime::$life,
            reply: Reply::$reply,
            args: $args,
            signature: $ts,
        }
    };
}

pub const SERVICES: &[Service] = &[
    service!(
        "notebooks",
        "notebook",
        Call::Host(Request::Notebook { .. }),
        Notebooks,
        Call,
        NotebookAction,
        "notebook:notebook",
        "publish(notebook: {id:string; label:string; version:number; show?:boolean; closed?:boolean; dirty?:boolean; cells?:Array<{language:string; text:string; executable?:boolean; running?:boolean; output?:string; renderable?:boolean; status?:Array<{text:string; action?:string}>}>}): Promise<{action:string; version:number; index?:number; text?:string} | null>"
    ),
    service!(
        "debug",
        "debugSession",
        Call::Host(Request::DebugSession { .. }),
        Debugging,
        Call,
        OptionalString,
        "session:session",
        "session(session: {id:string; label:string; status:'starting'|'running'|'stopped'|'ended'; output?:string; frames?:Array<{id:number; name:string; path?:string; line?:number; variables?:string[]; values?:Array<{line:number; text:string; source:string}>}>}): Promise<string | null>"
    ),
    service!(
        "tasks",
        "pickTask",
        Call::Host(Request::PickTask { .. }),
        Tasks,
        Call,
        OptionalString,
        "tasks:tasks",
        "pick(tasks: Array<{id:string; label:string; description?:string; detail?:string}>): Promise<string | null>"
    ),
    service!(
        "tests",
        "publishTests",
        Call::Host(Request::PublishTests { .. }),
        Testing,
        Call,
        Bool,
        "controller:controller",
        "publish(controller: {id:string; label?:string; disposed?:boolean; running?:boolean; run?:number; output?:string; coverage?:Array<{path:string; covered:number; total:number}>; profiles?:Array<{id:string; label:string; command:string; tag?:string}>; items?:Array<{id:string; label:string; parent?:string; tags?:string[]; state?:'idle'|'queued'|'running'|'passed'|'failed'|'skipped'|'errored'|'cancelled'; message?:string}>}): Promise<boolean>"
    ),
    service!(
        "documents",
        "snapshot",
        Call::Host(Request::Snapshot { .. }),
        DocumentsRead,
        Call,
        OptionalSnapshot,
        "uri:?str",
        "read(uri: string): Promise<DotDirSnapshot>"
    ),
    service!(
        "documents",
        "edit",
        Call::Host(Request::Edit { .. }),
        DocumentsWrite,
        Call,
        OptionalSnapshot,
        "uri:str revision:str edits:edits",
        "applyEdits(uri: string, revision: string, edits: DotDirEdit[]): Promise<DotDirSnapshot | null>"
    ),
    service!(
        "documents",
        "setSelection",
        Call::Host(Request::SetSelection { .. }),
        DocumentsWrite,
        Call,
        Snapshot,
        "uri:str range:range",
        "setSelection(uri: string, range: DotDirRange): Promise<DotDirSnapshot>"
    ),
    service!(
        "documents",
        "save",
        Call::Host(Request::Save { .. }),
        DocumentsWrite,
        Call,
        OptionalSnapshot,
        "uri:str saveAs:bool",
        "save(uri: string, saveAs: boolean): Promise<DotDirSnapshot | null>"
    ),
    service!(
        "documents",
        "watch",
        Call::Host(Request::Watch { .. }),
        DocumentsRead,
        Subscription,
        OptionalString,
        "id:u64 uri:?str enabled:bool",
        "onDidChange(uri: string | null, callback: (event: unknown) => void): {dispose(): void}"
    ),
    service!(
        "context",
        "contextKeys",
        Call::Host(Request::ContextKeys { .. }),
        Context,
        Call,
        ContextKeys,
        "",
        "keys(): Promise<Record<string, unknown>>"
    ),
    service!(
        "context",
        "evaluateWhen",
        Call::Host(Request::EvaluateWhen { .. }),
        Context,
        Call,
        Bool,
        "when:str",
        "evaluate(when: string): Promise<boolean>"
    ),
    service!(
        "files",
        "readText",
        Call::Host(Request::ReadText { .. }),
        FilesystemRead,
        Call,
        String,
        "uri:str limit:?u64",
        "readText(uri: string, limit?: number): Promise<string>"
    ),
    service!(
        "files",
        "readFile",
        Call::Host(Request::ReadFile { .. }),
        FilesystemRead,
        Call,
        Base64,
        "uri:str limit:?u64",
        "readFile(uri: string, limit?: number): Promise<Uint8Array>"
    ),
    service!(
        "files",
        "writeText",
        Call::Host(Request::WriteText { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "uri:str text:str",
        "writeText(uri: string, text: string): Promise<null>"
    ),
    service!(
        "files",
        "writeFile",
        Call::Host(Request::WriteFile { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "uri:str data:str",
        "writeFile(uri: string, data: Uint8Array): Promise<null>"
    ),
    service!(
        "files",
        "stat",
        Call::Host(Request::Stat { .. }),
        FilesystemRead,
        Call,
        Metadata,
        "uri:str",
        "stat(uri: string): Promise<{type: number; size: number; ctime: number; mtime: number}>"
    ),
    service!(
        "files",
        "readDirectory",
        Call::Host(Request::ReadDirectory { .. }),
        FilesystemRead,
        Call,
        Directory,
        "uri:str",
        "readDirectory(uri: string): Promise<[string, number][]>"
    ),
    service!(
        "files",
        "createDirectory",
        Call::Host(Request::CreateDirectory { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "uri:str",
        "createDirectory(uri: string): Promise<null>"
    ),
    service!(
        "files",
        "delete",
        Call::Host(Request::Delete { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "uri:str recursive:bool",
        "delete(uri: string, options?: {recursive?: boolean}): Promise<null>"
    ),
    service!(
        "files",
        "rename",
        Call::Host(Request::Rename { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "source:str target:str overwrite:bool",
        "rename(source: string, target: string, options?: {overwrite?: boolean}): Promise<null>"
    ),
    service!(
        "files",
        "copy",
        Call::Host(Request::Copy { .. }),
        FilesystemWrite,
        Call,
        Unit,
        "source:str target:str overwrite:bool",
        "copy(source: string, target: string, options?: {overwrite?: boolean}): Promise<null>"
    ),
    service!(
        "window",
        "openTerminal",
        Call::Window(GuestWindow::OpenTerminal { .. }),
        Terminal,
        Call,
        Unit,
        "name:str placement:placement",
        "openTerminal(name: string, placement?: {location:'panel'} | {location:'editor'; column?: number; preserveFocus?: boolean}): Promise<null>"
    ),
    service!(
        "window",
        "status",
        Call::Window(GuestWindow::Status { .. }),
        Status,
        Call,
        Unit,
        "handle:u64 text:?str tooltip:str",
        "status(text: string, tooltip?: string): Promise<DotDirStatus>"
    ),
    service!(
        "window",
        "notify",
        Call::Window(GuestWindow::Notify { .. }),
        Notifications,
        Call,
        Unit,
        "message:str severity:severity",
        "notify(message: string, severity?: 'info' | 'warning' | 'error'): Promise<null>"
    ),
    service!(
        "window",
        "progress",
        Call::Window(GuestWindow::Progress { .. }),
        Progress,
        Progress,
        Unit,
        "request:progress",
        "withProgress<T>(options: {title: string; notification?: boolean; cancellable?: boolean}, run: (progress: DotDirProgress, token: {readonly isCancellationRequested: boolean}) => Promise<T>): Promise<T>"
    ),
];
