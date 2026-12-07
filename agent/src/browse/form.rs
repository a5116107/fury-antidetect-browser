// SPDX-License-Identifier: AGPL-3.0-or-later
//! One explicitly targeted ordinary field; no submit, file or credential authority.
use super::{Page, ELEMENTS, MAX_ELEMENTS};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Fill,
    Select,
    Check,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    tab_id: String,
    expected_run_id: String,
    snapshot_id: String,
    element: usize,
    action: Action,
    text: Option<String>,
    values: Option<Vec<String>>,
    checked: Option<bool>,
}

impl Request {
    pub(crate) fn parse(params: &Value) -> Result<Self> {
        let request: Self = serde_json::from_value(params.clone())
            .map_err(|_| anyhow::anyhow!("page.formArguments"))?;
        ensure!(!request.id.trim().is_empty(), "page.formArguments");
        super::tabs::validate_id(&request.tab_id)?;
        ensure!(
            uuid::Uuid::parse_str(&request.expected_run_id).is_ok()
                && uuid::Uuid::parse_str(&request.snapshot_id).is_ok()
                && request.element < MAX_ELEMENTS,
            "page.formArguments"
        );
        let valid = match request.action {
            Action::Fill => {
                request
                    .text
                    .as_ref()
                    .is_some_and(|text| text.chars().count() <= 100_000)
                    && request.values.is_none()
                    && request.checked.is_none()
            }
            Action::Select => {
                request.values.as_ref().is_some_and(|values| {
                    values.len() <= 100
                        && values.iter().all(|v| v.chars().count() <= 8192)
                        && values
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == values.len()
                }) && request.text.is_none()
                    && request.checked.is_none()
            }
            Action::Check => {
                request.checked.is_some() && request.text.is_none() && request.values.is_none()
            }
        };
        ensure!(valid, "page.formArguments");
        Ok(request)
    }
}

// Both protocols use the same isolated world. References never enter the page
// world or the protocol response; a matching label is not a matching DOM node.
pub(super) const COMMON: &str = r#"
  const secret = e => e.type === 'password' || /(?:^|\s)(?:current-password|new-password|one-time-code|cc-[^\s]+)(?:\s|$)/i.test(e.getAttribute('autocomplete') || e.autocomplete || '');
  const blocked = e => e.matches(':disabled') || e.getAttribute('aria-disabled') === 'true' || !!e.closest('[inert]');
  const readonly = e => !!e.readOnly || e.getAttribute('aria-readonly') === 'true';
  const kind = e => {
    if (secret(e)) return 'secret';
    if (e.tagName === 'SELECT') {
      if (e.options.length > 200) return 'unsupported';
      let total=0;
      for (const o of e.options) { total+=o.value.length; if (o.value.length > 8192 || total > 16384) return 'unsupported'; }
      return 'select';
    }
    if (e.tagName === 'TEXTAREA') return 'fill';
    if (e.isContentEditable) return e.querySelector('input,select,textarea,button,[contenteditable]') ? 'unsupported' : 'fill';
    if (e.tagName !== 'INPUT') return 'unsupported';
    if (['checkbox','radio'].includes(e.type)) return 'check';
    return ['text','search','email','url','tel','number','date','datetime-local','month','time','week','color','range'].includes(e.type) ? 'fill' : 'unsupported';
  };
  const descriptor = e => JSON.stringify([e.tagName,e.id,e.getAttribute('name'),e.type,e.getAttribute('role'),e.getAttribute('autocomplete'),e.autocomplete,e.isContentEditable,blocked(e),readonly(e),
    e.getAttribute('aria-label'),e.getAttribute('placeholder'),e.getAttribute('min'),e.getAttribute('max'),e.getAttribute('step'),e.multiple,
    kind(e) === 'select' ? Array.from(e.options).map(o=>[o.value,o.label.slice(0,100),o.disabled,o.parentElement.disabled]) : null]);
  const info = e => {
    const k = kind(e);
    const out = {actions: blocked(e) || readonly(e) || k === 'secret' || k === 'unsupported' ? [] : [k]};
    if (readonly(e)) out.readonly = true;
    if (blocked(e)) out.disabled = true;
    if (k === 'check') out.checked = e.checked;
    if (k === 'select') {
      out.multiple = e.multiple;
      out.options = Array.from(e.options,o=>({value:o.value.slice(0,8192),label:o.label.slice(0,100),disabled:o.disabled || !!o.parentElement.disabled}));
    }
    return out;
  };
"#;

pub(super) async fn read(page: &mut Page, max_chars: usize) -> Result<Value> {
    let snapshot = json!(uuid::Uuid::now_v7().to_string());
    let script = format!(
        r#"(() => {{
  const all = {ELEMENTS};
  const els = all.slice(0,{MAX_ELEMENTS});
  {COMMON}
  globalThis.__furyFormSnapshot = {{id:{snapshot}, document, els, total:all.length, descriptors:els.map(descriptor)}};
  const label = e => (e.getAttribute('aria-label') || (e.labels && Array.from(e.labels,l=>{{const c=l.cloneNode(true);c.querySelectorAll('input,textarea,select,button,[contenteditable]').forEach(n=>n.remove());return c.textContent;}}).join(' ')) || e.innerText || (!secret(e) && e.type !== 'file' ? e.value : '') || e.getAttribute('placeholder') || e.getAttribute('title') || e.getAttribute('name') || '').replace(/\s+/g,' ').trim().slice(0,100);
  const text = (document.body ? document.body.innerText : '').replace(/\n{{3,}}/g,'\n\n');
  return {{url:location.href,title:document.title,text:text.slice(0,{max_chars}),text_truncated:text.length > {max_chars},snapshot_id:{snapshot},
    elements:els.map((e,n)=>{{
      const o = {{n,tag:e.tagName.toLowerCase(),label:label(e),form:info(e)}};
      if (e.type && e.tagName !== 'BUTTON') o.type=e.type;
      if (e.getAttribute('role')) o.role=e.getAttribute('role');
      if (e.href) o.href=e.href;
      if (blocked(e)) o.disabled=true;
      return o;
    }}),elements_total:all.length}};
}})()"#
    );
    page.eval(&script).await
}

pub(super) async fn apply(page: &mut Page, request: &Request) -> Result<Value> {
    let args = serde_json::to_string(request)?;
    let script = format!(
        r#"(() => {{
  const args = {args};
  const all = {ELEMENTS};
  {COMMON}
  const saved = globalThis.__furyFormSnapshot;
  const error = error => ({{error}});
  if (!saved || saved.id !== args.snapshot_id || saved.document !== document || all.length !== saved.total ||
      !saved.els.every((e,i)=>e === all[i] && descriptor(e) === saved.descriptors[i])) return error('page.formStale');
  const e = saved.els[args.element];
  if (!e || !e.isConnected || e.ownerDocument !== document) return error('page.formStale');
  if (secret(e)) return error('page.formSensitive');
  if (blocked(e) || readonly(e)) return error('page.formUnavailable');
  if (kind(e) !== args.action) return error('page.formUnsupported');
  const options = e.tagName === 'SELECT' ? Array.from(e.options) : [];
  if (args.action === 'select' && ((!e.multiple && args.values.length !== 1) || args.values.some(v=>{{
      const matches=options.filter(o=>o.value === v);
      return matches.length !== 1 || matches[0].disabled || matches[0].parentElement.disabled;
  }}))) return error('page.formOptions');
  if (args.action === 'check' && e.type === 'radio' && !args.checked) return error('page.formRadio');
  const matches = () => {{
    if (!e.isConnected || e.ownerDocument !== document || secret(e) || descriptor(e) !== saved.descriptors[args.element]) return false;
    if (args.action === 'fill') return (e.isContentEditable ? e.textContent : e.value) === args.text;
    if (args.action === 'check') return e.checked === args.checked;
    const selected=Array.from(e.selectedOptions,o=>o.value);
    return selected.length === args.values.length && selected.every(v=>args.values.includes(v));
  }};
  if (matches()) return {{element:args.element,status:'unchanged'}};
  try {{
    if (args.action === 'fill') {{
      if (e.isContentEditable) e.textContent=args.text;
      else Object.getOwnPropertyDescriptor(e.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype,'value').set.call(e,args.text);
    }} else if (args.action === 'check') {{
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'checked').set.call(e,args.checked);
    }} else {{
      for (const o of options) Object.getOwnPropertyDescriptor(HTMLOptionElement.prototype,'selected').set.call(o,args.values.includes(o.value));
    }}
    e.dispatchEvent(new Event('input',{{bubbles:true,composed:true}}));
    // A site's input handler may replace the field or change its type. Do not
    // send the next event into a detached or newly sensitive target.
    if (!e.isConnected || secret(e) || kind(e) !== args.action) return {{element:args.element,status:'unverified'}};
    e.dispatchEvent(new Event('change',{{bubbles:true}}));
    return {{element:args.element,status:matches() ? 'applied' : 'unverified'}};
  }} catch (_) {{ return {{element:args.element,status:'unverified'}}; }}
}})()"#
    );
    let result = page
        .eval(&script)
        .await
        .map_err(|_| anyhow::anyhow!("page.formResultUnknown"))?;
    if let Some(code) = result["error"].as_str() {
        anyhow::bail!("{code}");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Value {
        json!({"id":"p1","tab_id":"tab1","expected_run_id":uuid::Uuid::now_v7().to_string(),"snapshot_id":uuid::Uuid::now_v7().to_string(),"element":0,"action":"fill","text":"FORM_SECRET"})
    }
    #[test]
    fn only_one_bounded_field_action_is_accepted() {
        let mut value = request();
        assert!(Request::parse(&value).is_ok());
        value["action"] = json!("check");
        assert!(Request::parse(&value).is_err());
        value.as_object_mut().unwrap().remove("text");
        value["checked"] = json!(false);
        assert!(Request::parse(&value).is_ok());
        value["action"] = json!("select");
        value.as_object_mut().unwrap().remove("checked");
        value["values"] = json!([]);
        assert!(Request::parse(&value).is_ok());
        value["values"] = json!(["duplicate", "duplicate"]);
        assert!(Request::parse(&value).is_err());
    }
    #[test]
    fn malformed_context_and_unknown_arguments_are_secret_free() {
        for (key, value) in [
            ("element", json!(200)),
            ("snapshot_id", json!("old")),
            ("expected_run_id", json!("old")),
            ("tab_id", json!("../tab")),
            ("script", json!("FORM_SECRET")),
            ("action", json!("submit")),
            ("text", json!("x".repeat(100_001))),
        ] {
            let mut params = request();
            params[key] = value;
            let error = Request::parse(&params).unwrap_err().to_string();
            assert!(!error.contains("FORM_SECRET"));
        }
    }
}
