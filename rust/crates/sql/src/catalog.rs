//! Tables of the per-user data catalog as the completion needs them (`CatalogTable` / `CatalogColumn`, same JSON
//! keys as `catalog/<server>.json`). Reading/writing the files and collecting the catalog belong to the engine.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl CatalogColumn {
    pub fn new(name: &str, type_name: &str) -> Self {
        Self {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
            comment: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogTable {
    pub schema: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Estimate from `information_schema` (InnoDB statistics)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<bool>,
    pub columns: Vec<CatalogColumn>,
}

impl CatalogTable {
    pub fn qualified_name(&self) -> String {
        format!("{}.{}", self.schema, self.name)
    }

    /// Without the "VIEW" MySQL reports for views (catalogs collected before 4.1 still contain it)
    pub fn note(&self) -> Option<&str> {
        if self.view == Some(true) && self.comment.as_deref() == Some("VIEW") {
            None
        } else {
            self.comment.as_deref()
        }
    }
}
