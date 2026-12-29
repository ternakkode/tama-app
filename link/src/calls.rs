pub use prost::Message;

pub use crate::proto::{CallRefused, ClaimComputer, ClaimedComputer, Computer, ComputerProgram};

pub const PROTOBUF: &str = "application/protobuf";
pub const ACCEPTED: &str = "application/protobuf, application/json;q=0.5";
