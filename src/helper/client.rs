//! The tray's and the command line's side of the helper pipe.

use std::io::BufReader;
use std::time::Duration;

use super::protocol::{self, Command, Reply, Request};
use super::{PIPE_NAME, freshness};
use crate::error::{Code, Error, Result};
use crate::win32::pipe::{self, Peer};

/// Start of the reason of an error that the helper itself gave: it
/// understood the request and said no.
const REFUSED: &str = "the helper refused: ";

/// Whether `err` is an answer of the helper (a definite no), as opposed to
/// a lost connection or a timeout, after which nothing is known.
pub fn was_refused(err: &Error) -> bool {
    err.reason.starts_with(REFUSED)
}

/// Whether the helper said it holds no freeze for the program asked about
/// (it thawed it already, or never froze it).
pub fn was_not_frozen(err: &Error) -> bool {
    was_refused(err) && err.reason.ends_with(super::act::NOT_FROZEN)
}

/// How long a conversation may take before it is cut off.
const DEADLINE: Duration = Duration::from_secs(3);

/// The shorter limit of the tray's periodic question: it is asked on the
/// window thread, which must not stall.
const QUICK_DEADLINE: Duration = Duration::from_millis(1000);

/// Sends `command` to the helper. `Ok(None)` if no helper pipe exists (not
/// installed or not running); an error if something answers that is not the
/// helper (wrong account, wrong protocol).
pub fn ask(command: Command) -> Result<Option<Reply>> {
    ask_with(command, None, None, None, None, DEADLINE)
}

/// [`ask`] with the `after` of an `events` request.
pub fn ask_after(command: Command, after: Option<u64>) -> Result<Option<Reply>> {
    ask_with(command, after, None, None, None, QUICK_DEADLINE)
}

/// [`ask`] for `network` with the window in seconds.
pub fn ask_network(seconds: Option<u32>) -> Result<Option<Reply>> {
    // Also asked on the window's bridge thread: the short limit.
    ask_with(Command::Network, None, seconds, None, None, QUICK_DEADLINE)
}

/// [`ask`] for `stop_service` or `start_service` of the service `name`.
pub fn ask_service(command: Command, name: &str) -> Result<Option<Reply>> {
    ask_with(command, None, None, None, Some(name), DEADLINE)
}

/// [`ask`] for an acting verb on the process `pid` created at `created`.
pub fn ask_act(command: Command, pid: u32, created: u64) -> Result<Option<Reply>> {
    ask_with(command, None, None, Some((pid, created)), None, DEADLINE)
}

fn ask_with(
    command: Command,
    after: Option<u64>,
    seconds: Option<u32>,
    target: Option<(u32, u64)>,
    service: Option<&str>,
    deadline: Duration,
) -> Result<Option<Reply>> {
    let Some(mut conn) = pipe::connect_peer(PIPE_NAME, Duration::from_secs(1), Peer::Helper)?
    else {
        return Ok(None);
    };
    // The pipe name can be taken by any local user before the service
    // runs: only the service's own process counts as the helper.
    let service_pid = crate::win32::service::query(super::SERVICE_NAME)?.and_then(|info| info.pid);
    if service_pid.is_none() || pipe::server_pid(&conn) != service_pid {
        return Err(Error::new(
            Code::HelperUnreachable,
            "the pipe is not served by the helper service; not used",
        ));
    }
    let request = Request {
        v: protocol::VERSION,
        cmd: command,
        after,
        seconds,
        pid: target.map(|t| t.0),
        created: target.map(|t| t.1),
        service: service.map(str::to_owned),
    };
    let reply = pipe::with_deadline(deadline, || -> Result<Option<String>> {
        protocol::write_line(&mut conn, &request)?;
        protocol::read_line(&mut BufReader::new(&conn), protocol::MAX_REPLY)
    })?
    .ok_or_else(|| Error::new(Code::HelperProtocol, "the helper closed without an answer"))?;
    let reply: Reply = serde_json::from_str(&reply)
        .map_err(|e| Error::new(Code::HelperProtocol, format!("unreadable answer: {e}")))?;
    if reply.v != protocol::VERSION {
        return Err(Error::new(
            Code::HelperProtocol,
            format!("the helper speaks protocol {}", reply.v),
        ));
    }
    if !reply.ok {
        return Err(Error::new(
            Code::HelperProtocol,
            format!(
                "{REFUSED}{}",
                reply.error.unwrap_or_else(|| "no reason given".to_owned())
            ),
        ));
    }
    Ok(Some(reply))
}

/// A line telling how the running helper's version relates to this one,
/// or `None` when it matches or cannot be compared.
pub fn version_note(helper_version: &str) -> Option<String> {
    match freshness(helper_version, super::version()) {
        super::Freshness::Older => Some(format!(
            "the helper is older ({helper_version}) than this kaltstellen ({}); run `kaltstellen helper install` again to update it",
            super::version()
        )),
        super::Freshness::Newer => Some(format!(
            "the helper ({helper_version}) is newer than this kaltstellen ({})",
            super::version()
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_without_a_freeze_is_told_apart_from_other_refusals() {
        let refusal = |reason: &str| Error::new(Code::HelperProtocol, format!("{REFUSED}{reason}"));
        assert!(was_not_frozen(&refusal(crate::helper::act::NOT_FROZEN)));
        assert!(!was_not_frozen(&refusal("the role act is off")));
        let lost = Error::new(Code::HelperProtocol, "the helper closed without an answer");
        assert!(!was_not_frozen(&lost));
    }
}
