use thiserror::Error;

pub type Result<T> = std::result::Result<T, WdbxError>;

#[derive(Debug, Error)]
pub enum WdbxError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("CBOR canonicalization error: {0}")]
    Cbor(String),

    #[error("serialization error: {0}")]
    Serde(String),

    #[error("cryptographic error: {0}")]
    Crypto(String),

    #[error("invalid block digest at seq {seq}: {detail}")]
    DigestMismatch { seq: u64, detail: String },

    #[error("invalid signature at seq {seq}: {detail}")]
    InvalidSignature { seq: u64, detail: String },

    #[error("key error: {0}")]
    KeyError(String),

    #[error("WAL corruption at offset {offset}: {detail}")]
    WalCorrupt { offset: u64, detail: String },

    #[error("database locked by another writer: {0}")]
    Locked(String),

    #[error("invalid rewind target seq {requested} (head is {head})")]
    InvalidRewind { requested: u64, head: u64 },

    #[error("block not found: {0}")]
    NotFound(String),

    #[error("vector dimension mismatch: expected {expected}, got {actual}")]
    DimensionMismatch { expected: usize, actual: usize },

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("pattern table already exists: {0}")]
    DuplicateTable(String),

    #[error("duplicate pattern rejected in table {0}")]
    DuplicatePattern(String),

    #[error("pattern table {table} reached capacity {capacity}")]
    TableCapacityExceeded { table: String, capacity: usize },

    #[error("pattern query denied by scope policy: {0}")]
    ScopeDenied(String),

    #[error("read-only replica: {0}")]
    ReadOnly(String),

    #[error("replication rejected at seq {seq}: {detail}")]
    ReplicationRejected { seq: u64, detail: String },
}
