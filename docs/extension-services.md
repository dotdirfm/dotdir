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
    "owner": "example.tools",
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
types. Language requests and process startup retain
their existing transports. Passing the version check alone grants no permissions.

## Connection authority

The desktop records the host role, initial workspace trust and approved package
IDs at launch. Catalog updates may narrow those claims. A language host may
gain another ID when the desktop approves an optional dependency and its
dependencies. Trust changes retire the connection. Standard language servers
cannot call private extension services. Archive bridges retain scoped file
reads and lifecycle notifications.

This check isolates connections. Extensions sharing one Node process can still
access that process's resources. The host roster alone cannot authenticate a
particular JavaScript caller within that process.

## Filesystem calls

Both filesystem transports use the same version envelope as window events.
A call can finish with a result, a provider error, cancellation, timeout or
disconnect. Cancellation stops waiting and tells the adapter to skip remaining
work between provider calls. A provider operation already in progress may
still complete. Late replies are ignored. Dropping a watch sends its matching
unwatch while the originating connection is alive.

## Provider capabilities and ownership

The shared API exposes document requests, filesystem controls, language provider
capabilities, progress reports, output actions, marketplace actions and terminal
operations. The desktop negotiates standard LSP capabilities separately.
Terminal actions still carry operation-specific JSON data. Existing language RPC
and progress cancellation IDs retain their original transport.

Document requests identify the calling extension. The desktop checks membership
in the connection grant and current enablement. Event subscriptions retain the
subscriber's identity across callbacks. Garbage collection can release a lease
without a caller because the desktop also checks the issuing connection.

During migration some aggregate events (such as consolidated diagnostics) still
belong to a host. An adapter must enforce the identity of callbacks within its
own process. Use separate processes for mutually untrusted executable code.
