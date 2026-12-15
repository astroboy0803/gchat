use crate::cdp::{CdpClient, CdpError, CdpTransport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_GEMINI_URL: &str = "https://gemini.google.com/app";
const CDP_TIMEOUT: Duration = Duration::from_secs(30);

pub const GEMINI_BOOTSTRAP_JS: &str = r#"(() => {
  if (window.__gchatInstalled) return true;
  window.__gchatInstalled = true;
  const textOf = (el) => (el && (el.innerText || el.textContent) || '').trim();
  window.__gchatHealthCheck = () => {
    const href = String(window.location && window.location.href || '');
    const body = textOf(document.body).toLowerCase();
    if (href.includes('accounts.google.com') || document.querySelector('a[href*="accounts.google.com/ServiceLogin"]')) {
      return { status: 'auth_required', detail: 'Google login required' };
    }
    if (body.includes('unusual traffic') || document.querySelector('iframe[src*="recaptcha"]')) {
      return { status: 'auth_required', detail: 'CAPTCHA verification required' };
    }
    if (body.includes('reached your limit') || body.includes('too many requests')) {
      return { status: 'rate_limited', detail: 'Gemini rate limit reached' };
    }
    return { status: 'ok', detail: '' };
  };
  const visible = el => Boolean(el && el.getClientRects().length);
  const enabled = el => el && !el.disabled && el.getAttribute('aria-disabled') !== 'true';
  const menuButton = () => {
    const host = document.querySelector('[data-test-id="bard-mode-menu-button"], [data-test-id="model-selector"]');
    return host ? (host.matches('button') ? host : host.querySelector('button')) :
      document.querySelector('bard-mode-switcher button, button[aria-label*="model" i], button[aria-label*="模式挑選器"]');
  };
  const menuPanel = () => document.querySelector('[data-test-id="gem-mode-menu"], [data-test-id="bard-mode-popover-menu"], .cdk-overlay-pane [role="menu"], .cdk-overlay-pane [role="listbox"]');
  const menuItems = () => {
    const panel = menuPanel();
    if (!panel) return [];
    const specific = panel.querySelectorAll('[data-test-id^="bard-mode-option-"], [role="menuitemradio"]');
    return Array.from(specific.length ? specific : panel.querySelectorAll('[role="option"], [role="menuitem"]'))
      .filter(el => visible(el) && (specific.length || el.getAttribute('aria-expanded') === null));
  };
  const modelName = el => textOf(el.querySelector('.label')) || textOf(el).split('\n')[0].trim();
  const selected = el => el.getAttribute('aria-checked') === 'true' || el.getAttribute('aria-selected') === 'true' || el.classList.contains('selected');
  const available = el => enabled(el) && !String(el.getAttribute('data-mode-id') || '').startsWith('upsell') &&
    !el.querySelector('mat-icon[fonticon="lock"], mat-icon[data-mat-icon-name="lock"]');
  const openMenu = async () => {
    const deadline = performance.now() + 10000;
    while (performance.now() < deadline) {
      if (menuItems().length) return;
      const button = menuButton();
      if (visible(button) && enabled(button)) {
        button.click();
        const attemptDeadline = Math.min(deadline, performance.now() + 500);
        while (performance.now() < attemptDeadline) {
          if (menuItems().length) {
            await new Promise(r => setTimeout(r, 200));
            return;
          }
          await new Promise(r => setTimeout(r, 50));
        }
      }
      await new Promise(r => setTimeout(r, 50));
    }
    throw new Error('model menu timeout: selector or options missing');
  };
  const closeMenu = async () => {
    const waitForDetach = async () => {
      const detachDeadline = performance.now() + 200;
      while (document.querySelector('.cdk-overlay-backdrop') && performance.now() < detachDeadline)
        await new Promise(r => setTimeout(r, 25));
    };
    if (!menuItems().length) return await waitForDetach();
    const backdrop = document.querySelector('.cdk-overlay-backdrop');
    if (backdrop) backdrop.click();
    for (const target of [document.body, document]) {
      target?.dispatchEvent(new KeyboardEvent('keydown', {key:'Escape', code:'Escape', keyCode:27, which:27, bubbles:true}));
    }
    const dismissDeadline = performance.now() + 250;
    while (menuItems().length && performance.now() < dismissDeadline) await new Promise(r => setTimeout(r, 25));
    if (!menuItems().length) return await waitForDetach();
    menuButton()?.click();
    const deadline = performance.now() + 1500;
    while (menuItems().length && performance.now() < deadline) await new Promise(r => setTimeout(r, 25));
    if (menuItems().length) throw new Error('model menu did not close');
    await waitForDetach();
  };
  window.__gchatListModels = async () => {
    try {
      await openMenu();
      return menuItems().map(el => ({name:modelName(el), selected:selected(el), available:Boolean(available(el))})).filter(m => m.name);
    } finally { await closeMenu(); }
  };
  window.__gchatActiveModel = async () => {
    const models = await window.__gchatListModels();
    const active = models.filter(m => m.selected);
    if (active.length !== 1) throw new Error('expected exactly one selected model');
    return active[0].name;
  };
  window.__gchatSelectModel = async target => {
    try {
      await openMenu();
      const norm = String(target || '').trim().toLowerCase();
      const hit = menuItems().find(el => modelName(el).toLowerCase() === norm);
      if (!hit || !available(hit)) return false;
      hit.click();
      const deadline = performance.now() + 1500;
      while (menuItems().length && performance.now() < deadline) await new Promise(r => setTimeout(r, 25));
      return true;
    } finally { await closeMenu(); }
  };
  const responseNodes = () => {
    const nodes = document.querySelectorAll('model-response');
    return Array.from(nodes.length ? nodes : document.querySelectorAll('[data-response-id], .response-container'));
  };
  window.__gchatBaseline = () => ({ count: responseNodes().length });
  const editor = () => document.querySelector('rich-textarea [role="textbox"][contenteditable="true"], rich-textarea .ql-editor[contenteditable="true"], [role="textbox"][contenteditable="true"], rich-textarea textarea, textarea');
  const iconButton = names => Array.from(document.querySelectorAll('button')).find(b => visible(b) &&
    Array.from(b.querySelectorAll('mat-icon')).some(i => names.includes(i.getAttribute('fonticon') || i.getAttribute('data-mat-icon-name') || textOf(i))));
  const sendButton = () => iconButton(['arrow_upward', 'send']) || document.querySelector('button[data-test-id="send-button"], [data-test-id="send-button"] button, button[aria-label*="Send" i], button[aria-label="傳送訊息"], button[aria-label="送出"]');
  window.__gchatSubmit = async prompt => {
    const box = editor();
    if (!box || !visible(box)) return false;
    box.focus();
    if (box.isContentEditable) {
      const selection = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(box);
      selection.removeAllRanges();
      selection.addRange(range);
    } else { box.select(); }
    if (!document.execCommand('insertText', false, prompt)) return false;
    const inserted = box.isContentEditable ? box.innerText : box.value;
    if (inserted.trim() !== prompt.trim()) return false;
    const deadline = performance.now() + 5000;
    while (performance.now() < deadline) {
      const send = sendButton();
      if (visible(send) && enabled(send)) { send.click(); return true; }
      await new Promise(r => setTimeout(r, 50));
    }
    return false;
  };
  window.__gchatPollReply = () => {
    const nodes = responseNodes();
    const last = nodes[nodes.length - 1];
    const stop = iconButton(['stop', 'stop_circle']) || document.querySelector('button[aria-label*="Stop" i], button[aria-label*="停止"], button.stop-button');
    const thoughts = last ? Boolean(last.querySelector('model-thoughts, [data-test-id*="thought" i], .thought-container')) : false;
    const body = last && (
      [last.querySelector('message-content .markdown'), last.querySelector('message-content')]
        .find(el => el && !el.closest('model-thoughts') && textOf(el)) ||
      Array.from(last.querySelectorAll('.markdown'))
        .find(el => !el.closest('model-thoughts') && textOf(el)) ||
      last
    );
    return {
      count: nodes.length,
      generating: visible(stop),
      text: textOf(body),
      has_thoughts: thoughts,
      url: String(window.location && window.location.href || '')
    };
  };
  return true;
})()"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    pub selected: bool,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRequest {
    pub conversation_url: Option<String>,
    pub model: Option<String>,
    pub prompt: String,
    pub files: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskResponse {
    pub text: String,
    pub conversation_url: String,
    pub active_model: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum GeminiError {
    AuthRequired(String),
    RateLimited(String),
    ModelUnavailable(String),
    ModelAmbiguous(String),
    ModelSwitchFailed(String),
    ModelDriftDetected {
        requested: String,
        observed: String,
        conversation_url: String,
    },
    Timeout {
        conversation_url: String,
        partial_len: usize,
    },
    UncertainResult {
        reason: String,
        conversation_url: String,
    },
    #[serde(skip)]
    Cdp(CdpError),
    Protocol(String),
}

impl fmt::Display for GeminiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeminiError::AuthRequired(m) => write!(f, "AUTH_REQUIRED: {m}"),
            GeminiError::RateLimited(m) => write!(f, "RATE_LIMITED: {m}"),
            GeminiError::ModelUnavailable(m) => write!(f, "MODEL_UNAVAILABLE: {m}"),
            GeminiError::ModelAmbiguous(m) => write!(f, "MODEL_AMBIGUOUS: {m}"),
            GeminiError::ModelSwitchFailed(m) => write!(f, "MODEL_SWITCH_FAILED: {m}"),
            GeminiError::ModelDriftDetected {
                requested,
                observed,
                conversation_url,
            } => write!(
                f,
                "MODEL_DRIFT: requested={requested} observed={observed} submitted=true url={conversation_url}"
            ),
            GeminiError::Timeout {
                conversation_url,
                partial_len,
            } => write!(
                f,
                "TIMEOUT: submitted=true partial_len={partial_len} url={conversation_url}"
            ),
            GeminiError::UncertainResult {
                reason,
                conversation_url,
            } => write!(
                f,
                "UNCERTAIN_RESULT: submitted=true reason={reason} url={conversation_url}"
            ),
            GeminiError::Cdp(e) => write!(f, "CDP_ERROR: {e}"),
            GeminiError::Protocol(m) => write!(f, "PROTOCOL_ERROR: {m}"),
        }
    }
}

impl std::error::Error for GeminiError {}

impl From<CdpError> for GeminiError {
    fn from(value: CdpError) -> Self {
        GeminiError::Cdp(value)
    }
}

#[derive(Debug, Clone)]
pub struct PollConfig {
    pub max_polls: usize,
    pub poll_interval: Duration,
    pub required_stable_polls: usize,
    pub stable_duration: Duration,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            max_polls: 120,
            poll_interval: Duration::from_millis(750),
            required_stable_polls: 2,
            stable_duration: Duration::from_millis(1500),
        }
    }
}

pub struct GeminiPage<T: CdpTransport> {
    cdp: CdpClient<T>,
    session_id: Option<String>,
    poll: PollConfig,
}

impl<T: CdpTransport> GeminiPage<T> {
    pub fn new(cdp: CdpClient<T>) -> Self {
        Self {
            cdp,
            session_id: None,
            poll: PollConfig::default(),
        }
    }

    pub fn into_client(self) -> CdpClient<T> {
        self.cdp
    }

    pub fn with_poll_config(mut self, poll: PollConfig) -> Self {
        self.poll = poll;
        self
    }

    pub fn with_target_session(mut self, session_id: String) -> Self {
        self.session_id = Some(session_id);
        self
    }

    fn eval_json(&mut self, expr: &str) -> Result<Value, GeminiError> {
        self.eval_json_with_timeout(expr, CDP_TIMEOUT)
    }

    fn eval_json_with_timeout(
        &mut self,
        expr: &str,
        timeout: Duration,
    ) -> Result<Value, GeminiError> {
        let sid = self.session_id.as_deref();
        let res = self.cdp.call(
            "Runtime.evaluate",
            json!({ "expression": expr, "returnByValue": true, "awaitPromise": true }),
            sid,
            timeout,
        )?;
        if let Some(details) = res.get("exceptionDetails") {
            let text = details
                .pointer("/exception/description")
                .and_then(Value::as_str)
                .or_else(|| details.get("text").and_then(Value::as_str))
                .unwrap_or("JavaScript evaluation failed");
            return Err(GeminiError::Protocol(text.to_owned()));
        }
        res.pointer("/result/value")
            .cloned()
            .ok_or_else(|| GeminiError::Protocol("missing Runtime.evaluate result.value".into()))
    }

    fn navigate_and_check_health(&mut self, url: &str) -> Result<(), GeminiError> {
        let sid = self.session_id.as_deref();
        self.cdp.call("Page.enable", json!({}), sid, CDP_TIMEOUT)?;
        self.cdp
            .call("Network.enable", json!({}), sid, CDP_TIMEOUT)?;
        self.cdp.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": GEMINI_BOOTSTRAP_JS }),
            sid,
            CDP_TIMEOUT,
        )?;
        self.cdp
            .call("Page.navigate", json!({ "url": url }), sid, CDP_TIMEOUT)?;
        let deadline = Instant::now() + CDP_TIMEOUT;
        loop {
            let ready = self.eval_json_with_timeout(
                READY_JS,
                deadline.saturating_duration_since(Instant::now()),
            );
            if matches!(ready, Ok(Value::Bool(true))) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(GeminiError::Protocol(
                    "page readiness deadline exceeded".into(),
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.eval_json(GEMINI_BOOTSTRAP_JS)?;
        self.check_page_health()
    }

    fn check_page_health(&mut self) -> Result<(), GeminiError> {
        let status = self.eval_json(HEALTH_CHECK_JS)?;
        let kind = status
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("ok");
        let detail = status
            .get("detail")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        match kind {
            "ok" => Ok(()),
            "auth_required" => Err(GeminiError::AuthRequired(detail)),
            "rate_limited" => Err(GeminiError::RateLimited(detail)),
            other => Err(GeminiError::Protocol(format!(
                "unexpected health status: {other}"
            ))),
        }
    }

    pub fn list_models(&mut self) -> Result<Vec<ModelInfo>, GeminiError> {
        self.navigate_and_check_health(DEFAULT_GEMINI_URL)?;
        self.read_models_from_page()
    }

    fn read_models_from_page(&mut self) -> Result<Vec<ModelInfo>, GeminiError> {
        let val = self.eval_json(LIST_MODELS_JS)?;
        serde_json::from_value(val)
            .map_err(|e| GeminiError::Protocol(format!("invalid models payload: {e}")))
    }

    fn resolve_target_model<'a>(
        models: &'a [ModelInfo],
        target: &str,
    ) -> Result<&'a ModelInfo, GeminiError> {
        let norm = target.trim().to_ascii_lowercase();
        let exact: Vec<_> = models
            .iter()
            .filter(|m| m.name.trim().to_ascii_lowercase() == norm)
            .collect();
        if exact.len() == 1 {
            let m = exact[0];
            if !m.available {
                return Err(GeminiError::ModelUnavailable(format!(
                    "model '{}' is currently unavailable",
                    m.name
                )));
            }
            return Ok(m);
        }
        let matches: Vec<_> = models
            .iter()
            .filter(|m| m.name.trim().to_ascii_lowercase().starts_with(&norm))
            .collect();
        match matches.len() {
            0 => Err(GeminiError::ModelUnavailable(format!(
                "model '{}' not found",
                target
            ))),
            1 => {
                let m = matches[0];
                if !m.available {
                    return Err(GeminiError::ModelUnavailable(format!(
                        "model '{}' is currently unavailable",
                        m.name
                    )));
                }
                Ok(m)
            }
            _ => Err(GeminiError::ModelAmbiguous(format!(
                "model '{}' matched multiple entries",
                target
            ))),
        }
    }

    fn ensure_model(&mut self, target: &str) -> Result<String, GeminiError> {
        let models = self.read_models_from_page()?;
        let resolved = Self::resolve_target_model(&models, target)?.clone();
        if !resolved.selected {
            let expr = format!(
                "window.__gchatSelectModel({})",
                serde_json::to_string(&resolved.name).unwrap()
            );
            let clicked = self.eval_json(&expr)?;
            if clicked.as_bool() != Some(true) {
                return Err(GeminiError::ModelSwitchFailed(format!(
                    "failed to click model '{}'",
                    resolved.name
                )));
            }
        }
        let verified = self.read_active_model()?;
        if !verified.eq_ignore_ascii_case(&resolved.name) {
            return Err(GeminiError::ModelSwitchFailed(format!(
                "expected '{}', observed '{}'",
                resolved.name, verified
            )));
        }
        Ok(verified)
    }

    fn read_active_model(&mut self) -> Result<String, GeminiError> {
        let val = self.eval_json(ACTIVE_MODEL_JS)?;
        val.as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| GeminiError::Protocol("active model must be a string".into()))
    }

    pub fn ask(&mut self, req: AskRequest) -> Result<AskResponse, GeminiError> {
        let target_url = req
            .conversation_url
            .as_deref()
            .unwrap_or(DEFAULT_GEMINI_URL);
        self.navigate_and_check_health(target_url)?;

        let mut expected_model = if let Some(ref target) = req.model {
            Some(self.ensure_model(target)?)
        } else {
            None
        };

        if !req.files.is_empty() {
            let sid = self.session_id.as_deref();
            let paths: Vec<String> = req.files.iter().map(|p| p.display().to_string()).collect();
            let doc = self
                .cdp
                .call("DOM.getDocument", json!({}), sid, CDP_TIMEOUT)?;
            let root = doc
                .pointer("/root/nodeId")
                .and_then(Value::as_u64)
                .ok_or_else(|| GeminiError::Protocol("missing document nodeId".into()))?;
            let node = self.cdp.call(
                "DOM.querySelector",
                json!({"nodeId":root,"selector":"input[type=\"file\"]"}),
                sid,
                CDP_TIMEOUT,
            )?;
            let node_id = node
                .get("nodeId")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .ok_or_else(|| GeminiError::Protocol("file input missing".into()))?;
            self.cdp.call(
                "DOM.setFileInputFiles",
                json!({ "nodeId": node_id, "files": paths }),
                sid,
                CDP_TIMEOUT,
            )?;
            let ready = self.eval_json(ATTACHMENTS_READY_JS)?;
            if ready.as_bool() != Some(true) {
                return Err(GeminiError::Protocol("attachments not ready".into()));
            }
            if let Some(ref target) = expected_model {
                let recheck = self.read_active_model()?;
                if !recheck.eq_ignore_ascii_case(target) {
                    return Err(GeminiError::ModelSwitchFailed(format!(
                        "model changed after attachment upload: expected '{target}', got '{recheck}'"
                    )));
                }
            }
        }

        let active_before = match expected_model {
            Some(ref m) => m.clone(),
            None => self.read_active_model()?,
        };

        let _ = self.cdp.drain_events();
        let baseline = self.eval_json(BASELINE_JS)?;
        let prev_count = baseline.get("count").and_then(|v| v.as_u64()).unwrap_or(0);

        let submit_expr = format!(
            "window.__gchatSubmit({})",
            serde_json::to_string(&req.prompt).unwrap()
        );
        let submitted = self.eval_json(&submit_expr)?;
        if submitted.as_bool() != Some(true) {
            return Err(GeminiError::Protocol("failed to submit prompt".into()));
        }

        let mut last_text = String::new();
        let mut stable_polls = 0usize;
        let mut requests: HashMap<String, (bool, bool)> = HashMap::new();
        let mut stable_since = Instant::now();
        let mut latest_url = target_url.to_string();

        for _ in 0..self.poll.max_polls {
            if !self.poll.poll_interval.is_zero() {
                thread::sleep(self.poll.poll_interval);
            }
            self.check_page_health()?;

            let snap = self.eval_json(POLL_REPLY_JS)?;
            if self.cdp.dropped_events() > 0 {
                return Err(GeminiError::UncertainResult {
                    reason: "CDP events dropped".into(),
                    conversation_url: latest_url,
                });
            }
            for ev in self.cdp.drain_events() {
                if ev.session_id != self.session_id {
                    continue;
                }
                let Some(id) = ev.params.get("requestId").and_then(Value::as_str) else {
                    continue;
                };
                if ev.method == "Network.requestWillBeSent" {
                    let url = ev
                        .params
                        .pointer("/request/url")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if url.contains("StreamGenerate") || url.contains("batchexecute") {
                        requests.insert(id.to_string(), (false, false));
                    }
                } else if let Some(state) = requests.get_mut(id) {
                    match ev.method.as_str() {
                        "Network.responseReceived" => {
                            let status = ev
                                .params
                                .pointer("/response/status")
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0);
                            if !(200.0..300.0).contains(&status) {
                                return Err(GeminiError::UncertainResult {
                                    reason: "generation HTTP status not 2xx".into(),
                                    conversation_url: latest_url,
                                });
                            }
                            state.0 = true;
                        }
                        "Network.loadingFinished" => state.1 = true,
                        "Network.loadingFailed" => {
                            return Err(GeminiError::UncertainResult {
                                reason: "generation loadingFailed".into(),
                                conversation_url: latest_url,
                            })
                        }
                        _ => {}
                    }
                }
            }
            let count = snap.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
            let generating = snap
                .get("generating")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let text = snap
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(u) = snap.get("url").and_then(|v| v.as_str()) {
                if u.starts_with("https://gemini.google.com/") {
                    latest_url = u.to_string();
                }
            }

            if count > prev_count && !text.trim().is_empty() && !generating {
                if text == last_text {
                    stable_polls += 1;
                } else {
                    last_text = text;
                    stable_polls = 1;
                    stable_since = Instant::now();
                }
                if stable_polls >= self.poll.required_stable_polls
                    && stable_since.elapsed() >= self.poll.stable_duration
                    && !requests.is_empty()
                    && requests.values().all(|s| s.0 && s.1)
                {
                    let post_model = self.read_active_model()?;
                    if let Some(ref target) = expected_model.take() {
                        if !post_model.eq_ignore_ascii_case(target) {
                            return Err(GeminiError::ModelDriftDetected {
                                requested: target.clone(),
                                observed: post_model,
                                conversation_url: latest_url,
                            });
                        }
                    }
                    let mut warnings = Vec::new();
                    let has_thoughts = snap
                        .get("has_thoughts")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if active_before.to_ascii_lowercase().contains("thinking") && !has_thoughts {
                        warnings.push("possible_downgrade: no thinking summary observed".into());
                    }
                    return Ok(AskResponse {
                        text: last_text,
                        conversation_url: latest_url,
                        active_model: post_model,
                        warnings,
                    });
                }
            } else {
                last_text = text;
                stable_polls = 0;
                stable_since = Instant::now();
            }
        }

        Err(GeminiError::Timeout {
            conversation_url: latest_url,
            partial_len: last_text.len(),
        })
    }
}

const READY_JS: &str = r#"document.readyState !== 'loading' && Boolean(document.querySelector('rich-textarea [contenteditable="true"][role="textbox"], [role="textbox"], textarea, a[href*="accounts.google.com/ServiceLogin"], iframe[src*="recaptcha"]') || location.hostname === 'accounts.google.com' || /reached your limit|too many requests|unusual traffic/i.test(document.body?.innerText || ''))"#;
const ATTACHMENTS_READY_JS: &str = r#"(async () => {
 const deadline = performance.now() + 30000;
 while (performance.now() < deadline) {
  if (!document.querySelector('[role="progressbar"], .upload-progress') && document.querySelector('[data-test-id*="attachment"], .attachment-container, .file-preview')) return true;
  await new Promise(r => setTimeout(r, 100));
 }
 return false;
})()"#;

const HEALTH_CHECK_JS: &str = "window.__gchatHealthCheck()";
const LIST_MODELS_JS: &str = "window.__gchatListModels()";
const ACTIVE_MODEL_JS: &str = "window.__gchatActiveModel()";
const BASELINE_JS: &str = "window.__gchatBaseline()";
const POLL_REPLY_JS: &str = "window.__gchatPollReply()";

#[cfg(test)]
mod test;
