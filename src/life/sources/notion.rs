//! RED PROOF, NOT FOR MERGE. The names slice G1g's tests use, without what they do: no picker, no
//! picked-pages check, no path or host check, and nothing is read. The fix has the real module.

use crate::life::composio::{Life, LifeComposioError, Ran};
use reqwest::Method;
use serde_json::Value;

pub const SEARCH: &str = "NOTION_SEARCH_NOTION_PAGE";
pub const PAGE_MARKDOWN: &str = "NOTION_GET_PAGE_MARKDOWN";
pub const BLOCKS: &str = "NOTION_FETCH_BLOCK_CONTENTS";
pub const NOTION_HOST: &str = "https://api.notion.com";
pub const NOTION_VERSION: &str = "2022-06-28";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotionFail {
    Refused,
    Token,
    Unreachable,
}

#[derive(Debug, Clone, Default)]
pub struct NotionApi;

impl NotionApi {
    pub fn at(_base: &str) -> Result<Self, NotionFail> {
        Ok(NotionApi)
    }

    pub async fn send(&self, _token: &str, _method: Method, _path: &str, _query: &[(&str, &str)], _body: Option<&Value>, _picked: &[String]) -> Result<Value, NotionFail> {
        Err(NotionFail::Unreachable)
    }

    pub async fn check(&self, _token: &str) -> Result<(), NotionFail> {
        Err(NotionFail::Unreachable)
    }

    pub async fn page_text(&self, _token: &str, _page: &str, _picked: &[String]) -> Result<String, NotionFail> {
        Err(NotionFail::Unreachable)
    }
}

pub async fn read_page(_life: &Life<'_>, _session: Option<&str>, _slug: &'static str, _page: &str, _picked: &[String]) -> Result<Ran, LifeComposioError> {
    Err(LifeComposioError::Error("red proof".into()))
}
