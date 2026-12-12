//! UI-independent plumbing for standard LSP sessions.
//!
//! The desktop keeps process launch, workspace identity, document state and UI
//! scheduling. This crate owns the parts that only depend on the protocol:
//! JSON-RPC message construction, framing, and the pending-request table with
//! its deadlines and cancellation. See #387.

pub mod initialize;
pub mod message;
pub mod requests;
pub mod session;

pub use dotdir_language_protocol::{MAX_MESSAGE_SIZE, read_message, write_message};
pub use initialize::{Capabilities, SyncSettings, client_capabilities, initialize_params};
pub use message::{
    error_response, notification, notification_without_params, request, request_without_params,
    response, typed_notification, typed_request, typed_response,
};
pub use requests::{Entry, Requests};
pub use session::{Session, Setup};
