use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::io::{BufRead, Write};

pub const PROTOCOL: &str = "--dotdir-v1";
pub const EXECUTABLE_ENV: &str = "DOTDIR_NATIVE_EXECUTABLE";
/// Upper bound for one framed message, including both stdio directions.
pub const MAX_MESSAGE_SIZE: usize = 64 * 1024 * 1024;

pub fn read_message(reader: &mut impl BufRead) -> Result<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        ensure!(
            reader.read_line(&mut line)? > 0,
            "Language server closed its output"
        );
        if line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let length = length.context("Missing LSP Content-Length")?;
    ensure!(
        length <= MAX_MESSAGE_SIZE,
        "Language server reply exceeds the message limit"
    );
    let mut payload = vec![0; length];
    reader.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

pub fn write_message(writer: &mut impl Write, message: &Value) -> Result<()> {
    let payload = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", payload.len())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framed_messages_round_trip_with_utf8_lengths() {
        let message = serde_json::json!({"text": "🙂", "n": 1});
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).unwrap();
        assert!(bytes.starts_with(b"Content-Length: "));
        assert_eq!(
            read_message(&mut Cursor::new(bytes)).unwrap(),
            message,
            "the header counts UTF-8 bytes, not characters"
        );
    }

    #[test]
    fn extra_headers_and_header_case_are_accepted() {
        let body = br#"{"a":1}"#;
        let input = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc\r\n\r\n",
            body.len()
        );
        let mut input = input.into_bytes();
        input.extend_from_slice(body);
        assert_eq!(
            read_message(&mut Cursor::new(input)).unwrap(),
            serde_json::json!({"a": 1})
        );
    }

    #[test]
    fn malformed_frames_are_rejected() {
        let cases = [
            (Vec::new(), "closed its output"),
            (b"\r\n".to_vec(), "Missing LSP Content-Length"),
            (
                b"Content-Length: nope\r\n\r\n".to_vec(),
                "invalid digit found",
            ),
        ];
        for (input, expected) in cases {
            let error = read_message(&mut Cursor::new(input)).unwrap_err();
            assert!(
                format!("{error:#}").contains(expected),
                "{error:#} should mention {expected}"
            );
        }

        let oversized = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_SIZE + 1);
        let error = read_message(&mut Cursor::new(oversized.into_bytes())).unwrap_err();
        assert!(format!("{error:#}").contains("exceeds the message limit"));

        let error =
            read_message(&mut Cursor::new(b"Content-Length: 5\r\n\r\nab".to_vec())).unwrap_err();
        assert!(format!("{error:#}").contains("failed to fill whole buffer"));

        assert!(read_message(&mut Cursor::new(b"Content-Length: 3\r\n\r\nnul".to_vec())).is_err());
    }
}
