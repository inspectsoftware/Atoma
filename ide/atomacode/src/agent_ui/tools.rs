//! The agent window's tools for agents (ADR 0026, after Claude Code+'s gateway): agents
//! list, start, read and message threads, add to-dos, and show cards in the conversation,
//! through Atoma Code's MCP server (ADR 0017). Hubs are built on them.

use super::*;

/// The tools [`AgentPanel::mcp_tool`] answers.
pub const AGENT_TOOLS: [&str; 11] = [
    "threads_list",
    "thread_create",
    "thread_read",
    "thread_send",
    "todo_add",
    "show_visual",
    "computer_screenshot",
    "computer_click",
    "computer_type",
    "computer_key",
    "computer_scroll",
];

/// Computer use's pictures are at most this wide; coordinates are in their pixels.
const SHOT_WIDTH: u32 = 1280;

/// Threads one thread may start (a hub's workers, or any thread's helpers).
const MAX_CHILDREN: usize = 8;
/// What `thread_read` returns at most, in characters, from the end.
const READ_MAX: usize = 40_000;

/// The coordinator's first message in a hub of `n` workers.
pub(super) fn hub_prompt(goal: &str, n: u8) -> String {
    format!(
        "You coordinate a hub of up to {n} worker agents in Atoma Code. The goal:\n\n{goal}\n\n\
         Split the goal into parts that can be done apart. Give each worker its part with the \
         atomacode MCP tool thread_create, as a clear prompt that stands on its own. Follow \
         them with threads_list and thread_read, answer or redirect them with thread_send, \
         then check and combine their work and report here. Do a part yourself only when it \
         can't be split."
    )
}

impl AgentPanel {
    /// The thread an MCP session token belongs to.
    fn caller_id(&self, token: &str) -> Option<String> {
        self.callers.lock().ok()?.get(token).cloned()
    }

    fn live_mut(&mut self, id: &str) -> Option<&mut Session> {
        let parked = self.parked.iter_mut().map(|p| &mut p.session);
        self.session
            .iter_mut()
            .chain(parked)
            .find(|s| s.thread.meta.id == id)
    }

    /// Answers one of [`AGENT_TOOLS`] for the agent session with `token`.
    pub fn mcp_tool(
        &mut self,
        tool: &str,
        args: &serde_json::Value,
        token: &str,
        ctx: &egui::Context,
    ) -> Result<String, String> {
        let str_arg = |k: &str| args.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        let need = |k: &str| {
            str_arg(k)
                .filter(|v| !v.trim().is_empty())
                .ok_or(format!("{tool} needs {k}"))
        };
        let caller = self.caller_id(token);
        let dir = self
            .threads_dir()
            .ok_or("No folder is open in Atoma Code")?;
        match tool {
            "threads_list" => {
                let rows = self.task_rows();
                let mut out = String::new();
                for r in rows {
                    let state = r.sub.rsplit(" · ").next().unwrap_or("");
                    let state = if r.rank == 5 { "Earlier" } else { state };
                    out += &format!(
                        "{}\t{}\t{}\t{state}{}\n",
                        r.id,
                        r.title,
                        self.name(&r.meta.agent),
                        r.meta
                            .parent
                            .as_ref()
                            .map_or_else(String::new, |p| format!("\tstarted by {p}"))
                    );
                }
                Ok(if out.is_empty() {
                    "No threads in this folder.".into()
                } else {
                    format!("id\ttitle\tagent\tstate\n{out}")
                })
            }
            "thread_create" => {
                let prompt = need("prompt")?;
                let parent = caller
                    .clone()
                    .ok_or("Only an agent thread can start threads")?;
                let children = self
                    .task_rows()
                    .iter()
                    .filter(|r| r.meta.parent.as_deref() == Some(parent.as_str()) && r.meta.worker)
                    .count();
                let cap = self
                    .live_mut(&parent)
                    .and_then(|s| s.thread.meta.hub)
                    .map_or(MAX_CHILDREN, usize::from);
                if children >= cap {
                    return Err(format!("This thread has started its {cap} threads already"));
                }
                let agent = match str_arg("agent") {
                    Some(a) if self.spec(&a).is_some() => a,
                    Some(a) => {
                        return Err(format!("No agent {a} in Atoma Code's [agents] settings"));
                    }
                    None => {
                        let fallback = self.current.clone();
                        self.live_mut(&parent)
                            .map_or(fallback, |s| s.thread.meta.agent.clone())
                    }
                };
                let folder = self.folder.clone().ok_or("No folder is open")?;
                let mut t = Thread::new(&agent, &folder, Some(&dir));
                t.edit_meta(|m| {
                    m.parent = Some(parent);
                    m.worker = true;
                    if let Some(title) = str_arg("title") {
                        m.title = title.chars().take(60).collect();
                    }
                });
                let id = t.meta.id.clone();
                let mut s = Session::new(t);
                self.start_session(&mut s, ctx).map_err(|e| work::why(&e))?;
                s.prompt_with(&prompt, None, Vec::new());
                let root = folder;
                self.parked.push(Parked {
                    session: s,
                    view: View {
                        root,
                        ..View::default()
                    },
                    attention: None,
                });
                Ok(format!(
                    "Started thread {id}. Follow it with threads_list and thread_read."
                ))
            }
            "thread_read" => {
                let id = need("id")?;
                let text = match self.live_mut(&id) {
                    Some(s) => s.thread.markdown(),
                    None => Thread::load(&dir.join(format!("{id}.jsonl")))
                        .map_err(|_| format!("No thread {id}"))?
                        .0
                        .markdown(),
                };
                let n = text.chars().count();
                Ok(if n > READ_MAX {
                    text.chars().skip(n - READ_MAX).collect()
                } else {
                    text
                })
            }
            "thread_send" => {
                let (id, message) = (need("id")?, need("message")?);
                if caller.as_deref() == Some(id.as_str()) {
                    return Err("A thread can't send to itself".into());
                }
                if let Some(i) = self
                    .parked
                    .iter()
                    .position(|p| p.session.thread.meta.id == id)
                {
                    let mut p = self.parked.remove(i);
                    let r = self.start_session(&mut p.session, ctx);
                    if r.is_ok() {
                        p.session.prompt_with(&message, None, Vec::new());
                    }
                    self.parked.insert(i, p);
                    r.map_err(|e| work::why(&e))?;
                } else if self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.thread.meta.id == id)
                {
                    let mut s = self.session.take().unwrap_or_else(|| unreachable!());
                    let r = self.start_session(&mut s, ctx);
                    if r.is_ok() {
                        s.prompt_with(&message, None, Vec::new());
                    }
                    self.session = Some(s);
                    r.map_err(|e| work::why(&e))?;
                } else {
                    let (t, _) = Thread::load(&dir.join(format!("{id}.jsonl")))
                        .map_err(|_| format!("No thread {id}"))?;
                    let root = t.meta.folder.clone();
                    let mut s = Session::new(t);
                    self.start_session(&mut s, ctx).map_err(|e| work::why(&e))?;
                    s.prompt_with(&message, None, Vec::new());
                    self.parked.push(Parked {
                        session: s,
                        view: View {
                            root,
                            ..View::default()
                        },
                        attention: None,
                    });
                }
                Ok(format!("Sent to {id}"))
            }
            "todo_add" => {
                let text = need("text")?;
                let mut board = crate::board::Board::load(&dir);
                let id = board.next_id();
                board.todos.push(crate::board::Todo {
                    id,
                    text,
                    thread: None,
                    done: false,
                });
                board.save(&dir)?;
                self.board = board;
                Ok("Added to the Board".into())
            }
            "show_visual" => {
                let markdown = need("markdown")?;
                let title = str_arg("title");
                let choices: Vec<String> = args
                    .get("choices")
                    .and_then(|c| c.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str())
                            .take(8)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let id = caller.ok_or("Only an agent thread can show a card")?;
                let s = self.live_mut(&id).ok_or("The thread isn't running")?;
                s.thread.add_visual(title, markdown, choices);
                Ok(
                    "Shown to the user. If it has choices, their pick comes as the next message."
                        .into(),
                )
            }
            t if t.starts_with("computer_") => {
                let id = caller.ok_or("Only an agent thread can use the computer")?;
                self.computer(t, args, &id)
            }
            _ => Err(format!("Unknown tool {tool}")),
        }
    }
}

impl AgentPanel {
    /// The `computer_` tools, for a thread the user allowed (ADR 0026). Each action goes
    /// into the thread's transcript as a log line.
    fn computer(
        &mut self,
        tool: &str,
        args: &serde_json::Value,
        id: &str,
    ) -> Result<String, String> {
        let allowed = self.live_mut(id).is_some_and(|s| s.thread.meta.computer);
        if !allowed {
            return Err(
                "Computer use is off for this thread. The user can turn it on in \
                        Atoma Code's Thread menu."
                    .into(),
            );
        }
        let scale = self.shot_scale.get(id).copied().unwrap_or(1.0);
        let at = |k: &str| -> Result<i32, String> {
            let v = args
                .get(k)
                .and_then(serde_json::Value::as_i64)
                .ok_or(format!("{tool} needs {k}"))?;
            Ok((v as f32 / scale).round() as i32)
        };
        let (done, log) = match tool {
            "computer_screenshot" => {
                let shot = crate::screen::screen()?;
                let (png, s) = shot.png(SHOT_WIDTH)?;
                self.shot_scale.insert(id.to_owned(), s);
                use base64::Engine as _;
                let b64 = base64::engine::general_purpose::STANDARD.encode(png);
                let w = (shot.width as f32 * s) as u32;
                let h = (shot.height as f32 * s) as u32;
                (
                    format!("{}{b64}\nThe screen, {w}x{h}.", crate::mcp::IMAGE_PREFIX),
                    "Computer use: looked at the screen".to_owned(),
                )
            }
            "computer_click" => {
                let (x, y) = (at("x")?, at("y")?);
                let right = args.get("button").and_then(|b| b.as_str()) == Some("right");
                let double = args.get("double").and_then(serde_json::Value::as_bool) == Some(true);
                crate::screen::click(x, y, right, double)?;
                let what = match (right, double) {
                    (true, _) => "right-clicked",
                    (false, true) => "double-clicked",
                    _ => "clicked",
                };
                ("Done".into(), format!("Computer use: {what} at {x}, {y}"))
            }
            "computer_type" => {
                let text = args
                    .get("text")
                    .and_then(|t| t.as_str())
                    .ok_or("computer_type needs text")?;
                crate::screen::type_text(text)?;
                let shown: String = text.chars().take(60).collect();
                ("Done".into(), format!("Computer use: typed “{shown}”"))
            }
            "computer_key" => {
                let keys = args
                    .get("keys")
                    .and_then(|t| t.as_str())
                    .ok_or("computer_key needs keys")?;
                let vks: Option<Vec<u16>> = keys.split('+').map(crate::screen::vk).collect();
                let vks = vks.ok_or(format!("Unknown key in {keys}"))?;
                crate::screen::press(&vks)?;
                ("Done".into(), format!("Computer use: pressed {keys}"))
            }
            "computer_scroll" => {
                let (x, y) = (at("x")?, at("y")?);
                let amount = args
                    .get("amount")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0) as i32;
                crate::screen::scroll(x, y, amount.clamp(-20, 20))?;
                (
                    "Done".into(),
                    format!("Computer use: scrolled {amount} at {x}, {y}"),
                )
            }
            _ => return Err(format!("Unknown tool {tool}")),
        };
        if let Some(s) = self.live_mut(id) {
            s.thread.note_action(log);
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_prompt_names_its_tools() {
        let p = hub_prompt("ship the shop", 3);
        assert!(
            p.contains("up to 3 worker")
                && p.contains("thread_create")
                && p.contains("ship the shop")
        );
    }
}
