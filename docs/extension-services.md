# Extension host services

The command and language hosts exchange window events through the same versioned
frame. The command transport carries it in `window.event`. The language transport
carries it in the JSON-RPC parameters of `dotdir/window`. Both directions require
the exact protocol version. This version is independent of package manifest and
importer versions.

```json
{
  "protocol": 1,
  "event": {
    "kind": "document",
    "id": 17,
    "action": "edit",
    "uri": "file:///project/example.ts",
    "revision": "42",
    "edits": [
      {
        "start": { "line": 0, "character": 0 },
        "end": { "line": 0, "character": 3 },
        "text": "let"
      }
    ]
  }
}
```

The document request schema lives in `dotdir_extension_api::services`.
Treat the revision as opaque and return the value supplied by the editor.
Workspace text edits carry a SHA-256 digest of the expected contents. The desktop
checks the revision or digest and validates ranges before applying edits.

Request IDs and registration handles belong to the connection that issued them.
A document response carries the same ID and either a value or an error. Dropping
the host invalidates its weak reply endpoints. Reusing an ID in another host
does not transfer ownership.

This is an incremental extraction. Window events still include desktop-specific
types. Dedicated filesystem RPC, language requests and process startup retain
their existing transports. Passing the version check alone grants no permissions.
