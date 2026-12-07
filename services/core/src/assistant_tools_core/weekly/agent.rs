//! Validate the retained weekly tool identity without enabling new decisions.
use crate::assistant_model::{
    self,
    agent::registry::{InstalledTool, ToolDomain},
};
use sha2::{Digest, Sha256};

pub(crate) const TOOL_NAME: &str = "prepare_weekly_discount";
pub(crate) const TOOL_VERSION: &str = "core-weekly-discount-v1";
pub(crate) const TOOL_SCHEMA: &str = r#"{"type":"object","additionalProperties":false,"properties":{"discount_percent":{"type":"integer","minimum":0,"maximum":99},"reason":{"type":"string","minLength":2,"maxLength":240}},"required":["discount_percent","reason"]}"#;
pub(crate) fn validate_installed_tool(tool: &InstalledTool) -> Result<(), assistant_model::Error> {
    if tool.name != TOOL_NAME
        || tool.domain != ToolDomain::RegisteredCore
        || tool.version != TOOL_VERSION
        || tool.schema_sha256 != <[u8; 32]>::from(Sha256::digest(TOOL_SCHEMA.as_bytes()))
    {
        return Err(assistant_model::Error::Forbidden);
    }
    Ok(())
}
