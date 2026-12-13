use crate::sandbox::BrowserController;
use crate::sandbox::service::BROWSER_DOWN_RETRY;
use super::ToolError;
use serde_json::{json, Value};

fn require_browser(controller: Option<&BrowserController>) -> Result<&BrowserController, ToolError> {
    controller.ok_or_else(|| ToolError::Execution(
        format!("{BROWSER_DOWN_RETRY} Nothing was opened.")
    ))
}

pub async fn browser_navigate(args: &Value) -> Result<Value, ToolError> {
    browser_navigate_with_controller(None, args).await
}

pub async fn browser_navigate_with_controller(
    controller: Option<&BrowserController>,
    args: &Value,
) -> Result<Value, ToolError> {
    let url = args["url"]
        .as_str()
        .ok_or_else(|| ToolError::InvalidArgs("Missing url".into()))?;

    let ctrl = require_browser(controller)?;
    let nav = ctrl.navigate(url).await
        .map_err(|e| ToolError::Execution(format!("Browser navigation failed: {}", e)))?;
    Ok(json!({
        "status": "navigated",
        "url": nav.url,
        "title": nav.title,
        "status_code": nav.status_code,
        "message": format!("Navigated to {}", nav.url)
    }))
}

pub const PLACEHOLDER_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

pub async fn browser_screenshot(args: &Value) -> Result<Value, ToolError> {
    browser_screenshot_with_controller(None, args).await
}

pub async fn browser_screenshot_with_controller(
    controller: Option<&BrowserController>,
    _args: &Value,
) -> Result<Value, ToolError> {
    let timestamp = chrono::Utc::now().to_rfc3339();

    let ctrl = require_browser(controller)?;
    let current_url = ctrl.current_url.lock().await.clone().unwrap_or_else(|| "about:blank".to_string());
    let b64 = ctrl.capture_screenshot().await
        .map_err(|e| ToolError::Execution(format!("Browser screenshot failed: {}", e)))?;
    Ok(json!({
        "status": "captured",
        "format": "jpeg",
        "url": current_url,
        "image_base64": b64,
        "timestamp": timestamp
    }))
}

pub async fn browser_extract(args: &Value) -> Result<Value, ToolError> {
    browser_extract_with_controller(None, args).await
}

pub async fn browser_extract_with_controller(
    controller: Option<&BrowserController>,
    _args: &Value,
) -> Result<Value, ToolError> {
    let ctrl = require_browser(controller)?;
    let content = ctrl.extract_content().await
        .map_err(|e| ToolError::Execution(format!("Browser extraction failed: {}", e)))?;
    Ok(json!({
        "status": "extracted",
        "content": content
    }))
}

pub async fn browser_click(args: &Value) -> Result<Value, ToolError> {
    browser_click_with_controller(None, args).await
}

pub async fn browser_click_with_controller(
    controller: Option<&BrowserController>,
    args: &Value,
) -> Result<Value, ToolError> {
    let selector = args["selector"]
        .as_str()
        .ok_or_else(|| ToolError::InvalidArgs("Missing selector".into()))?;

    let ctrl = require_browser(controller)?;
    ctrl.click(selector).await
        .map_err(|e| ToolError::Execution(format!("Failed to click selector '{}': {}", selector, e)))?;

    Ok(json!({
        "status": "clicked",
        "selector": selector,
        "message": format!("Clicked element: {}", selector)
    }))
}

pub async fn browser_type(args: &Value) -> Result<Value, ToolError> {
    browser_type_with_controller(None, args).await
}

pub async fn browser_type_with_controller(
    controller: Option<&BrowserController>,
    args: &Value,
) -> Result<Value, ToolError> {
    let selector = args["selector"]
        .as_str()
        .ok_or_else(|| ToolError::InvalidArgs("Missing selector".into()))?;
    let text = args["text"]
        .as_str()
        .ok_or_else(|| ToolError::InvalidArgs("Missing text".into()))?;

    let ctrl = require_browser(controller)?;
    ctrl.type_text(selector, text).await
        .map_err(|e| ToolError::Execution(format!("Failed to type into '{}': {}", selector, e)))?;

    Ok(json!({
        "status": "typed",
        "selector": selector,
        "text": text,
        "message": format!("Typed into {}: {}", selector, text)
    }))
}
