//! OpenSSH transports for user-created profiles. Arguments are passed directly
//! to the system client. Never interpret remote names as local commands.
use super::*;

#[cfg(unix)]
pub fn executable() -> std::path::PathBuf {
    "/usr/bin/ssh".into()
}
#[cfg(windows)]
pub fn executable() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32/OpenSSH/ssh.exe")
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub(super) fn transport_options(p: &Profile) -> Result<Vec<String>> {
    let host = p.field("host");
    ensure!(
        p.protocol == "sftp" && (valid_name(host) || host.parse::<std::net::Ipv6Addr>().is_ok()),
        "Invalid SSH host or alias"
    );
    let mut args = vec![
        "-a".into(),
        "-x".into(),
        "-oClearAllForwardings=yes".into(),
        "-oPermitLocalCommand=no".into(),
        "-oConnectTimeout=15".into(),
        "-oServerAliveInterval=15".into(),
        "-oServerAliveCountMax=2".into(),
        "-oStrictHostKeyChecking=ask".into(),
        "-oRemoteCommand=none".into(),
    ];
    if !p.user().is_empty() {
        ensure!(valid_name(p.user()), "Invalid SSH user");
        args.extend(["-l".into(), p.user().into()]);
    }
    if !p.field("port").is_empty() {
        let port = p.field("port").parse::<std::num::NonZeroU16>()?;
        args.extend(["-p".into(), port.to_string()]);
    }
    Ok(args)
}

pub fn arguments(p: &Profile, terminal: Option<&[String]>) -> Result<Vec<String>> {
    let mut args = transport_options(p)?;
    let host = p.field("host");
    if let Some(parts) = terminal {
        ensure!(
            parts.iter().all(|s| component(s)),
            "Invalid remote directory"
        );
        let root = p.root().trim_end_matches('/');
        let mut path = if p.root().starts_with('/') {
            root.to_owned()
        } else if root.is_empty() {
            ".".to_owned()
        } else {
            format!("./{root}")
        };
        for part in parts {
            path.push('/');
            path.push_str(part);
        }
        if path.is_empty() {
            path.push('/');
        }
        // OpenSSH sends one command string to the remote login shell. Only
        // support POSIX login shells here, with literal path components.
        let quoted = path.replace('\'', "'\"'\"'");
        args.extend([
            "-tt".into(),
            "--".into(),
            host.into(),
            format!("cd '{quoted}' && exec \"${{SHELL:-/bin/sh}}\" -l"),
        ]);
    } else {
        args.extend([
            "-T".into(),
            "-s".into(),
            "--".into(),
            host.into(),
            "sftp".into(),
        ]);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_destination_and_shell_paths_are_separate() {
        let mut p: Profile = serde_json::from_str(
            r#"{"protocol":"sftp","name":"lab","host":"build-linux","port":"2222","root":"work"}"#,
        )
        .unwrap();
        assert!(arguments(&p, None).unwrap().ends_with(&[
            "--".into(),
            "build-linux".into(),
            "sftp".into()
        ]));
        let args = arguments(&p, Some(&["it's a $file".into()])).unwrap();
        assert!(
            args.last()
                .unwrap()
                .starts_with("cd './work/it'\"'\"'s a $file' &&")
        );
        for name in ["-F", "user@host", "alias file", "a/b", "bad\nname"] {
            p.fields.insert("host".into(), name.into());
            assert!(arguments(&p, None).is_err());
        }
    }
}

/// Suggest literal aliases only. Leave patterns, Match, Include, ProxyJump
/// and all option evaluation to OpenSSH at connection time.
pub fn aliases(text: &str) -> Vec<String> {
    let mut hosts = std::collections::BTreeSet::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if let Some((key, rest)) = line.split_once([' ', '\t', '='])
            && key.eq_ignore_ascii_case("Host")
        {
            for alias in rest.trim_start_matches([' ', '\t', '=']).split_whitespace() {
                if valid_name(alias) {
                    hosts.insert(alias.to_string());
                }
            }
        }
    }
    hosts.into_iter().collect()
}
#[test]
fn only_suggest_literal_ssh_aliases() {
    assert_eq!(
        aliases(
            " Host lab demo *.org !foo # no\n HostName private\nHOST=demo\nMatch exec foo\nHost -oBad\n"
        ),
        ["demo", "lab"]
    );
}
