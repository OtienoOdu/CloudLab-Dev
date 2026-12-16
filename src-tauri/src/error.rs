use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CloudLabError {
    #[error("Validation error: {0}")]
    Validation(String),

    #[error("VirtualBox not found: {0}")]
    VirtualBoxNotFound(String),

    #[error("VirtualBox command failed: {0}")]
    VirtualBoxCommand(String),

    #[error("Resource limit exceeded: {0}")]
    ResourceLimit(String),

    #[error("Port conflict: {0}")]
    PortConflict(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("SSH error: {0}")]
    Ssh(String),

    #[error("Provisioning error: {0}")]
    Provisioning(String),

    #[error("Provisioning cancelled by user")]
    Cancelled,

    #[error("Deployment error: {0}")]
    Deployment(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("I/O error: {0}")]
    Io(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("{0}")]
    External(String),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

impl Serialize for CloudLabError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let code = match self {
            CloudLabError::Validation(_) => "VALIDATION_ERROR",
            CloudLabError::VirtualBoxNotFound(_) => "VBOX_NOT_FOUND",
            CloudLabError::VirtualBoxCommand(_) => "VBOX_COMMAND_FAILED",
            CloudLabError::ResourceLimit(_) => "RESOURCE_LIMIT",
            CloudLabError::PortConflict(_) => "PORT_CONFLICT",
            CloudLabError::Database(_) => "DATABASE_ERROR",
            CloudLabError::Ssh(_) => "SSH_ERROR",
            CloudLabError::Provisioning(_) => "PROVISIONING_ERROR",
            CloudLabError::Cancelled => "CANCELLED",
            CloudLabError::Deployment(_) => "DEPLOYMENT_ERROR",
            CloudLabError::NotFound(_) => "NOT_FOUND",
            CloudLabError::Io(_) => "IO_ERROR",
            CloudLabError::Network(_) => "NETWORK_ERROR",
            CloudLabError::External(_) => "EXTERNAL_ERROR",
        };
        let payload = ErrorPayload {
            code: code.to_string(),
            message: self.to_string(),
        };
        payload.serialize(serializer)
    }
}

impl From<rusqlite::Error> for CloudLabError {
    fn from(e: rusqlite::Error) -> Self {
        CloudLabError::Database(e.to_string())
    }
}

impl From<std::io::Error> for CloudLabError {
    fn from(e: std::io::Error) -> Self {
        CloudLabError::Io(e.to_string())
    }
}

impl From<reqwest::Error> for CloudLabError {
    fn from(e: reqwest::Error) -> Self {
        CloudLabError::Network(e.to_string())
    }
}

pub type AppResult<T> = Result<T, CloudLabError>;
