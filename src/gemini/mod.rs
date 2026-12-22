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
  const promptSelector = '[data-test-id="prompt-input"], rich-textarea [contenteditable="true"], rich-textarea textarea, [role="textbox"][contenteditable="true"]';
  window.__gchatHasEditor = () => Boolean(document.querySelector(promptSelector));
  window.__gchatHealthCheck = () => {
    const href = String(window.location && window.location.href || '');
    const editor = document.querySelector(promptSelector);
    const protectedContent = 'section[data-test-id="model-response"], model-response, [data-model-response-turn-id], [role="textbox"], [contenteditable="true"], user-query, [data-test-id="user-query"], nav, aside';
    const notices = Array.from(document.querySelectorAll('[role="alert"], [role="dialog"], [role="status"], .snackbar, snack-bar-container'))
      .filter(el => !el.closest(protectedContent)).map(textOf).join(' ');
    let pageText = '';
    if (!editor && document.body) {
      const copy = document.body.cloneNode(true);
      copy.querySelectorAll(protectedContent).forEach(el => el.remove());
      pageText = textOf(copy);
    }
    const body = (notices || pageText).toLowerCase();
    const loginContent = 'section[data-test-id="model-response"], model-response, [data-model-response-turn-id], user-query, [data-test-id="user-query"], [data-test-id="prompt-input"], rich-textarea, [role="textbox"][contenteditable="true"]';
    const loginLinks = Array.from(document.querySelectorAll('a[href*="accounts.google.com/ServiceLogin"]'));
    if (href.includes('accounts.google.com') || loginLinks.some(link => !link.closest(loginContent))) {
      return { status: 'auth_required', detail: 'Google login required' };
    }
    if (body.includes('unusual traffic') || (!editor && document.querySelector('iframe[src*="recaptcha"]'))) {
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
  const menuPanel = () => {
    const id = menuButton()?.id;
    const panel = id && Array.from(document.querySelectorAll('div[data-base-ui-portal] [role="menu"][data-open]'))
      .find(el => (el.getAttribute('aria-labelledby') || '').split(/\s+/).includes(id));
    return panel || document.querySelector('[data-test-id="gem-mode-menu"], [data-test-id="bard-mode-popover-menu"], .cdk-overlay-pane [role="menu"], .cdk-overlay-pane [role="listbox"]');
  };
  const menuItems = () => {
    const panel = menuPanel();
    if (!panel) return [];
    const specific = panel.querySelectorAll('[data-test-id^="bard-mode-option-"], [role="menuitemradio"]');
    return Array.from(specific.length ? specific : panel.querySelectorAll('[role="option"], [role="menuitem"]'))
      .filter(el => visible(el) && (specific.length || el.getAttribute('aria-expanded') === null));
  };
  const modelParts = el => {
    const label = el.querySelector('.label');
    if (label) return {name:textOf(label), description:null};
    const spans = Array.from(el.querySelectorAll('span')).filter(e => !e.closest('[aria-hidden="true"]'));
    const parts = spans.map(textOf).filter(t => t && !/^(全新|New)$/i.test(t));
    return {name:parts[parts.length-1] || '', description:parts.length > 1 ? parts[0] : null};
  };
  const modelName = el => modelParts(el).name;
  const selected = el => el.getAttribute('aria-checked') === 'true' || el.getAttribute('aria-selected') === 'true' || el.classList.contains('selected');
  const available = el => enabled(el) && !String(el.getAttribute('data-mode-id') || '').startsWith('upsell') &&
    !String(el.getAttribute('data-test-id') || '').includes('upsell') &&
    !/locked/i.test(el.getAttribute('aria-description') || '') &&
    !Array.from(el.querySelectorAll('[aria-hidden="true"]')).some(e => textOf(e) === 'lock') &&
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
    throw new Error(!menuButton() ? 'model button missing' : !menuPanel() ? 'model menu did not open' : 'model menu has no options');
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
    for (const target of [document.activeElement, document.body, document]) {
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
  window.__gchatListModels = async (waitForStable = true) => {
    try {
      await openMenu();
      if (waitForStable) {
        const deadline = performance.now() + 3000;
        let count = menuItems().length, changed = performance.now();
        while (performance.now() < deadline && performance.now() - changed < 600) {
          await new Promise(r => setTimeout(r, 50));
          const next = menuItems().length;
          if (next !== count) { count = next; changed = performance.now(); }
        }
      }
      return menuItems().map(el => ({...modelParts(el), selected:selected(el), available:Boolean(available(el))})).filter(m => m.name);
    } finally { await closeMenu(); }
  };
  window.__gchatActiveModel = async () => {
    const models = await window.__gchatListModels(false);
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
    const modern = document.querySelectorAll('section[data-test-id="model-response"][data-turn-status]');
    if (modern.length) return Array.from(modern);
    const nodes = document.querySelectorAll('model-response');
    return Array.from(nodes.length ? nodes : document.querySelectorAll('[data-response-id], .response-container'));
  };
  const turnId = node => node && (node.getAttribute?.('data-model-response-turn-id') || node.querySelector('[data-model-response-turn-id]')?.getAttribute('data-model-response-turn-id')) || null;
  window.__gchatBaseline = () => { const nodes=responseNodes(); return {count:nodes.length, last_id:turnId(nodes[nodes.length-1])}; };
  window.__gchatHistoryBaseline = async () => {
    const deadline=performance.now()+10000;
    let count=0, changed=performance.now();
    while(performance.now()<deadline) {
      const snapshot=window.__gchatBaseline();
      if(snapshot.count!==count) {count=snapshot.count;changed=performance.now();}
      if(count>0 && performance.now()-changed>=600) return snapshot;
      await new Promise(r=>setTimeout(r,50));
    }
    throw new Error('conversation history unavailable or unstable; prompt not sent');
  };
  const editor = () => document.querySelector('[data-test-id="prompt-input"][data-lexical-editor][contenteditable="true"], rich-textarea [role="textbox"][contenteditable="true"], rich-textarea .ql-editor[contenteditable="true"], [role="textbox"][contenteditable="true"], rich-textarea textarea, textarea');
  const iconButton = names => Array.from(document.querySelectorAll('button')).find(b => visible(b) &&
    Array.from(b.querySelectorAll('mat-icon, span[aria-hidden="true"]')).some(i => names.includes(i.getAttribute('fonticon') || i.getAttribute('data-mat-icon-name') || textOf(i))));
  const sendButton = () => document.querySelector('button[data-test-id="send-button"]') || iconButton(['arrow_upward', 'send']) || document.querySelector('button[data-test-id="send-button"], [data-test-id="send-button"] button, button[aria-label*="Send" i], button[aria-label="傳送訊息"], button[aria-label="送出"]');
  window.__gchatSubmit = async prompt => {
    const box = editor();
    if (!box || !visible(box)) return false;
    const deadline = performance.now() + 5000;
    const hasFocus = () => document.activeElement === box || Boolean(box.contains && box.contains(document.activeElement));
    let stableSince = null;
    while (performance.now() < deadline) {
      if (!hasFocus()) { box.focus(); stableSince = null; }
      if (hasFocus()) {
        if (stableSince === null) stableSince = performance.now();
        if (performance.now() - stableSince >= 300) {
          if (box.isContentEditable) {
            const selection = window.getSelection();
            const range = document.createRange();
            range.selectNodeContents(box);
            selection.removeAllRanges();
            selection.addRange(range);
          } else { box.select(); }
          await new Promise(r => setTimeout(r, 100));
          if (hasFocus() && performance.now() < deadline) return true;
          stableSince = null;
        }
      } else { stableSince = null; }
      await new Promise(r => setTimeout(r, 25));
    }
    return false;
  };
  window.__gchatSend = async prompt => {
    const box = editor();
    window.__gchatSendFailure = '';
    const deadline = performance.now() + 20000;
    while (performance.now() < deadline) {
      const send = sendButton();
      const actual = box ? String(box.isContentEditable ? box.innerText : box.value) : '';
      const same = actual.trim() === prompt.trim();
      window.__gchatSendFailure = same ? 'send button unavailable; prompt not sent' :
        'editor content mismatch: expected_length=' + prompt.length + ' actual_length=' + actual.length + '; prompt not sent';
      if (same && visible(send) && enabled(send)) { send.click(); return true; }
      await new Promise(r => setTimeout(r, 50));
    }
    return false;
  };
  const renderReply = node => {
    const blocks = [];
    const ticks = text => '`'.repeat(Math.max(0, ...(text.match(/`+/g) || []).map(run => run.length)) + 1);
    const render = (el, depth = 0) => {
      if (el.nodeType === 3) return el.nodeValue || '';
      if (el.nodeType !== 1) return '';
      if (el.matches('button, [aria-hidden="true"], [data-testid="chat-response-action-bar"]')) return '';
      if (el.matches('math, .katex, .katex-display')) {
        const annotation = el.querySelector('annotation[encoding="application/x-tex"]');
        if (annotation) {
          const display = el.getAttribute('display') === 'block' || Boolean(el.closest('.katex-display')) || Boolean(el.querySelector('math[display="block"]'));
          const delimiter = display ? '$$' : '$';
          blocks.push(delimiter + (annotation.textContent || '') + delimiter);
          const token = '\u0001GCHAT' + (blocks.length-1) + '\u0002';
          return display ? '\n' + token + '\n' : token;
        }
      }
      if (el.matches('[data-testid="code-block"], pre')) {
        const pre = el.matches('pre') ? el : el.querySelector('pre');
        const code = pre && (pre.querySelector('code') || pre);
        if (!code) return '';
        const language = el.querySelector('[role="region"][aria-label]')?.getAttribute('aria-label') || '';
        const text = code.textContent || '';
        const fence = ticks(text).padEnd(3, '`');
        const block = fence + language + '\n' + text + (text.endsWith('\n') ? '' : '\n') + fence;
        blocks.push(block);
        return '\n\u0001GCHAT' + (blocks.length-1) + '\u0002\n';
      }
      if (el.tagName === 'A') {
        const text=Array.from(el.childNodes).map(c=>render(c,depth)).join('');
        const href=el.getAttribute('href') || '';
        return /^https?:\/\//i.test(href) && text!==href ? '['+text+']('+href.replace(/\)/g,'%29')+')' : text;
      }
      if (el.tagName === 'CODE') {
        const text = Array.from(el.childNodes).map(c => render(c, depth)).join('');
        const delimiter = ticks(text);
        const pad = text.startsWith('`') || text.endsWith('`') ? ' ' : '';
        return delimiter + pad + text + pad + delimiter;
      }
      if (el.tagName === 'TABLE') {
        const rows = Array.from(el.querySelectorAll('tr')).filter(row => {
          let parent = row.parentElement;
          while (parent && parent !== el) { if (parent.tagName === 'TABLE') return false; parent = parent.parentElement; }
          return parent === el;
        }).map(row => Array.from(row.children).filter(c => /^(TH|TD)$/.test(c.tagName)).map(cell =>
          Array.from(cell.childNodes).map(c => render(c, depth)).join('').trim().replace(/\s+/g, ' ').replace(/\|/g, '\\|')));
        if (!rows.length) return '';
        const width = Math.max(...rows.map(row => row.length));
        const line = row => '| ' + Array.from({length:width}, (_,i) => row[i] || '').join(' | ') + ' |';
        return '\n' + [line(rows[0]), line(Array(width).fill('---')), ...rows.slice(1).map(line)].join('\n') + '\n';
      }
      if (el.tagName === 'BR') return '\n';
      if (el.tagName === 'UL' || el.tagName === 'OL') {
        return '\n' + Array.from(el.children).map(child => render(child, depth)).join('');
      }
      if (el.tagName === 'LI') {
        const parent = el.parentElement;
        const index = Array.from(parent.children).indexOf(el) + Number(parent.getAttribute('start') || 1);
        const nodes=Array.from(el.childNodes);
        const first=nodes.find(n=>n.nodeType===1 || (n.nodeValue || '').trim());
        const duplicate=parent.tagName==='OL' && first?.nodeType===1 && nodes.some(n=>n!==first && n.nodeType===1 && /^(P|DIV)$/.test(n.tagName)) && (first.textContent || '').trim()===index+'.';
        const text=nodes.filter(n=>!duplicate || n!==first).map(c=>render(c,depth+1)).join('').trim().replace(/\n{2,}/g, '\n');
        return '  '.repeat(depth) + (parent.tagName === 'OL' ? index + '. ' : '- ') + text + '\n';
      }
      const text = Array.from(el.childNodes).map(c => render(c, depth)).join('');
      if (/^H[1-6]$/.test(el.tagName)) return '\n' + '#'.repeat(Number(el.tagName[1])) + ' ' + text.trim() + '\n';
      if(el.tagName==='P') return text + (depth ? '\n' : '\n\n');
      return /^(DIV|SECTION)$/.test(el.tagName) ? text + '\n' : text;
    };
    return render(node).replace(/\n{3,}/g, '\n\n').trim()
      .replace(/\u0001GCHAT(\d+)\u0002/g, (_, index) => blocks[Number(index)]);
  };
  window.__gchatPollReply = () => {
    const nodes = responseNodes();
    const last = nodes[nodes.length - 1];
    const stop = document.querySelector('button[data-test-id="stop-button"]') || iconButton(['stop', 'stop_circle']) || document.querySelector('button[aria-label*="Stop" i], button[aria-label*="停止"], button.stop-button');
    const thoughts = last ? Boolean(last.querySelector('model-thoughts, [data-test-id*="thought" i], .thought-container')) : false;
    const body = last && (
      [last.querySelector('message-content .markdown'), last.querySelector('message-content')]
        .find(el => el && !el.closest('model-thoughts') && textOf(el)) ||
      Array.from(last.querySelectorAll('.markdown'))
        .find(el => !el.closest('model-thoughts') && textOf(el)) ||
      last
    );
    const modern = Boolean(last && last.getAttribute && last.getAttribute('data-turn-status') !== null);
    const settled = modern && last.getAttribute('data-turn-status') === 'settled';
    const content = modern && last.querySelector('[data-model-response-turn-id]');
    return {
      count: nodes.length,
      modern, settled, last_id:turnId(last),
      generating: visible(stop) || (modern && !settled),
      text: modern ? (content ? renderReply(content) : '') : textOf(body),
      has_thoughts: thoughts,
      url: String(window.location && window.location.href || '')
    };
  };
  return true;
})()"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub selected: bool,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRequest {
    pub conversation_url: Option<String>,
    #[serde(default)]
    pub model_explicit: bool,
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
                "UNCERTAIN_RESULT: submitted={} reason={reason} url={conversation_url}",
                if reason.contains("submitted=unknown") { "unknown" } else { "true" }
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

    fn send_checked(&mut self, expression: &str, url: &str) -> Result<Value, GeminiError> {
        self.eval_json(expression)
            .map_err(|error| GeminiError::UncertainResult {
                reason: format!("submitted=unknown; do not resend: {error}"),
                conversation_url: url.into(),
            })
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
        self.read_models_from_page(true)
    }

    fn read_models_from_page(
        &mut self,
        wait_for_stable: bool,
    ) -> Result<Vec<ModelInfo>, GeminiError> {
        let val = self.eval_json(if wait_for_stable {
            LIST_MODELS_JS
        } else {
            "window.__gchatListModels(false)"
        })?;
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
            .filter(|m| {
                m.name.trim().to_ascii_lowercase() == norm
                    || m.description
                        .as_ref()
                        .is_some_and(|d| d.trim().to_ascii_lowercase() == norm)
            })
            .collect();
        if exact.len() > 1 {
            return Err(GeminiError::ModelAmbiguous(target.into()));
        }
        if exact.len() == 1 {
            let m = exact[0];
            if models
                .iter()
                .filter(|other| other.name.eq_ignore_ascii_case(&m.name))
                .count()
                > 1
            {
                return Err(GeminiError::ModelAmbiguous(target.into()));
            }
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
                if models
                    .iter()
                    .filter(|other| other.name.eq_ignore_ascii_case(&m.name))
                    .count()
                    > 1
                {
                    return Err(GeminiError::ModelAmbiguous(target.into()));
                }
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
        let models = self.read_models_from_page(false)?;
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

        let baseline = self.eval_json(if req.conversation_url.is_some() {
            "window.__gchatHistoryBaseline()"
        } else {
            BASELINE_JS
        })?;
        let previous_id = baseline
            .get("last_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let prev_count = baseline.get("count").and_then(|v| v.as_u64()).unwrap_or(0);

        let submit_expr = format!(
            "window.__gchatSubmit({})",
            serde_json::to_string(&req.prompt).unwrap()
        );
        let submitted = self.eval_json(&submit_expr)?;
        if submitted.as_bool() != Some(true) {
            return Err(GeminiError::Protocol(
                "input focus could not stabilize; prompt not sent".into(),
            ));
        }

        self.cdp.call(
            "Input.insertText",
            json!({"text":req.prompt}),
            self.session_id.as_deref(),
            CDP_TIMEOUT,
        )?;
        let send = format!(
            "window.__gchatSend({})",
            serde_json::to_string(&req.prompt).unwrap()
        );
        let _ = self.cdp.drain_events();
        let dropped_before_send = self.cdp.dropped_events();
        if self.send_checked(&send, target_url)?.as_bool() != Some(true) {
            let detail = self.eval_json("window.__gchatSendFailure")?;
            return Err(GeminiError::Protocol(
                detail
                    .as_str()
                    .unwrap_or("send button unavailable; prompt not sent")
                    .into(),
            ));
        }

        let mut last_text = String::new();
        let mut stable_polls = 0usize;
        let mut requests: HashMap<String, (bool, bool)> = HashMap::new();
        let mut stable_since = Instant::now();
        let mut graphql = std::collections::HashSet::new();
        let mut aborted: HashMap<String, Instant> = HashMap::new();
        let mut latest_url = target_url.to_string();

        for _ in 0..self.poll.max_polls {
            if !self.poll.poll_interval.is_zero() {
                thread::sleep(self.poll.poll_interval);
            }
            self.check_page_health()
                .map_err(|error| submitted_error(error, &latest_url))?;

            let snap = self
                .eval_json(POLL_REPLY_JS)
                .map_err(|error| submitted_error(error, &latest_url))?;
            if let Some(url) = snap.get("url").and_then(Value::as_str) {
                if url.starts_with("https://gemini.google.com/") {
                    latest_url = url.to_owned();
                }
            }
            if self.cdp.dropped_events() > dropped_before_send {
                return Err(GeminiError::UncertainResult {
                    reason: "CDP events dropped".into(),
                    conversation_url: latest_url,
                });
            }
            let modern = snap.get("modern").and_then(Value::as_bool).unwrap_or(false);
            let settled = snap
                .get("settled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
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
                    if url.contains("executeGraphqlStream") {
                        graphql.insert(id.to_owned());
                    }
                    if url.contains("executeGraphqlStream")
                        || url.contains("StreamGenerate")
                        || (!modern && url.contains("batchexecute"))
                    {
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
                            if graphql.contains(id)
                                && ev.params.get("errorText").and_then(Value::as_str)
                                    == Some("net::ERR_ABORTED")
                            {
                                aborted.insert(id.to_owned(), Instant::now());
                                continue;
                            }
                            return Err(GeminiError::UncertainResult {
                                reason: "generation loadingFailed".into(),
                                conversation_url: latest_url,
                            });
                        }
                        _ => {}
                    }
                }
            }
            if !settled
                && aborted
                    .values()
                    .any(|time| time.elapsed() >= Duration::from_millis(1500))
            {
                return Err(GeminiError::UncertainResult {
                    reason: "GraphQL aborted before settled".into(),
                    conversation_url: latest_url,
                });
            }
            if settled {
                aborted.clear();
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

            if count > prev_count
                && !text.trim().is_empty()
                && !generating
                && (!modern || settled)
                && (!modern
                    || snap
                        .get("last_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| Some(id) != previous_id.as_deref()))
            {
                if text == last_text {
                    stable_polls += 1;
                } else {
                    last_text = text;
                    stable_polls = 1;
                    stable_since = Instant::now();
                }
                if stable_polls >= self.poll.required_stable_polls
                    && stable_since.elapsed() >= self.poll.stable_duration
                    && if modern {
                        !graphql.is_empty()
                            && graphql
                                .iter()
                                .all(|id| requests.get(id).is_some_and(|state| state.0))
                    } else {
                        !requests.is_empty() && requests.values().all(|s| s.0 && s.1)
                    }
                {
                    let mut warnings = Vec::new();
                    let post_model = match self.read_active_model() {
                        Ok(model) => model,
                        Err(error) if !req.model_explicit => {
                            warnings.push(format!("model_not_reverified: {error}"));
                            active_before.clone()
                        }
                        Err(error) => return Err(submitted_error(error, &latest_url)),
                    };
                    if let Some(ref target) = expected_model.take() {
                        if !post_model.eq_ignore_ascii_case(target) {
                            return Err(GeminiError::ModelDriftDetected {
                                requested: target.clone(),
                                observed: post_model,
                                conversation_url: latest_url,
                            });
                        }
                    }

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

        if !aborted.is_empty() {
            return Err(GeminiError::UncertainResult {
                reason: "GraphQL aborted before settled".into(),
                conversation_url: latest_url,
            });
        }
        Err(GeminiError::Timeout {
            conversation_url: latest_url,
            partial_len: last_text.len(),
        })
    }
}

fn submitted_error(error: GeminiError, url: &str) -> GeminiError {
    match error {
        GeminiError::AuthRequired(detail) => {
            GeminiError::AuthRequired(format!("submitted=true url={url}: {detail}"))
        }
        GeminiError::RateLimited(detail) => {
            GeminiError::RateLimited(format!("submitted=true url={url}: {detail}"))
        }
        other => GeminiError::UncertainResult {
            reason: other.to_string(),
            conversation_url: url.into(),
        },
    }
}

const READY_JS: &str = r#"document.readyState !== 'loading' && Boolean((window.__gchatHasEditor && window.__gchatHasEditor()) || location.hostname === 'accounts.google.com' || (window.__gchatHealthCheck && window.__gchatHealthCheck().status !== 'ok'))"#;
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
