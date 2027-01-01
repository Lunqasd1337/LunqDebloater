use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::System::EventLog::{
    EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender,
    EvtRenderEventXml, EVT_HANDLE,
};

use crate::backend::EventLogBackend;
use crate::native::{from_wide_null, to_wide_null};

const APPX_CHANNEL: &str = "Microsoft-Windows-AppXDeploymentServer/Operational";

struct EvtHandleGuard(EVT_HANDLE);

impl Drop for EvtHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { EvtClose(self.0) };
        }
    }
}

/// Reads recent AppX deployment diagnostic messages matching a deployment `ActivityId`.
pub struct NativeEventLogBackend;

impl NativeEventLogBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeEventLogBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl EventLogBackend for NativeEventLogBackend {
    fn query_appx_deployment_events(&self, activity_id: &str, max_events: usize) -> Vec<String> {
        if activity_id.trim().is_empty() || max_events == 0 {
            return Vec::new();
        }

        let normalized_id = if activity_id.starts_with('{') {
            activity_id.to_string()
        } else {
            format!("{{{activity_id}}}")
        };
        let query = format!("*[System[Correlation[@ActivityID='{normalized_id}']]]");
        let channel_w = to_wide_null(APPX_CHANNEL);
        let query_w = to_wide_null(&query);

        let Ok(query_handle) = (unsafe {
            EvtQuery(
                None,
                PCWSTR(channel_w.as_ptr()),
                PCWSTR(query_w.as_ptr()),
                EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
            )
        }) else {
            return Vec::new();
        };
        let _q_guard = EvtHandleGuard(query_handle);

        let mut events = vec![0isize; max_events];
        let mut returned = 0u32;
        if unsafe { EvtNext(query_handle, &mut events, 2000, 0, &mut returned) }.is_err() {
            return Vec::new();
        }

        let mut messages = Vec::with_capacity(returned as usize);
        for &raw_evt in &events[..returned as usize] {
            let evt = EVT_HANDLE(raw_evt);
            let _evt_guard = EvtHandleGuard(evt);
            if let Some(xml) = render_event_xml(evt) {
                messages.push(summarize_event_xml(&xml));
            }
        }

        messages
    }
}

fn render_event_xml(evt: EVT_HANDLE) -> Option<String> {
    unsafe {
        let mut buf_used = 0u32;
        let mut prop_count = 0u32;
        let _ = EvtRender(
            None,
            evt,
            EvtRenderEventXml.0,
            0,
            None,
            &mut buf_used,
            &mut prop_count,
        );
        if buf_used == 0 {
            return None;
        }
        let mut buf = vec![0u16; (buf_used as usize).div_ceil(2)];
        EvtRender(
            None,
            evt,
            EvtRenderEventXml.0,
            (buf.len() * 2) as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut buf_used,
            &mut prop_count,
        )
        .ok()?;
        Some(from_wide_null(&buf))
    }
}

fn summarize_event_xml(xml: &str) -> String {
    let event_id = extract_tag(xml, "EventID").unwrap_or_default();
    let mut details = Vec::new();
    for marker in ["ErrorText", "error", "Message"] {
        if let Some(val) = extract_named_data(xml, marker) {
            details.push(val);
        }
    }
    if details.is_empty() {
        if event_id.is_empty() {
            xml.chars().take(240).collect()
        } else {
            format!(
                "EventID {event_id}: {}",
                xml.chars().take(200).collect::<String>()
            )
        }
    } else if event_id.is_empty() {
        details.join(" | ")
    } else {
        format!("EventID {event_id}: {}", details.join(" | "))
    }
}

fn extract_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim())
}

fn extract_named_data(xml: &str, name: &str) -> Option<String> {
    let needle = format!("Name=\"{name}\"");
    let pos = xml.find(&needle)?;
    let rest = &xml[pos..];
    let gt = rest.find('>')? + 1;
    let end = rest[gt..].find("</Data>")? + gt;
    let val = rest[gt..end].trim();
    (!val.is_empty()).then(|| val.to_string())
}
