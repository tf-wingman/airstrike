//! Only a leading command from the authenticated user can grant edit or run
//! authority for a turn. Quoted source and model output are never parsed here.

use airstrike_model::AgentRole;
use airstrike_storage::{Error, Result};

const DEFAULT_GOAL: &str = "Exercise one important repeat-safe workflow and improve its deterministic coverage if the first run exposes a gap.";

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) enum Mode {
    Chat,
    Review,
    Discover,
    Edit,
    Run,
    Iterate,
}

impl Mode {
    pub(super) fn launches(self) -> bool {
        self == Self::Run || self == Self::Iterate
    }

    pub(super) fn parse(role: AgentRole, content: &str) -> Result<(Self, &str, &str)> {
        if content.len() > 64 * 1024 || content.contains('\0') {
            return Err(Error::Invalid("Use a text request of up to 64 KiB.".into()));
        }
        let (request, reference) = content
            .split_once("\n\nAirStrike context (reference only)\n")
            .unwrap_or((content, ""));
        let (prefix, rest) = request
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((request.trim(), ""));
        let (mode, prompt) = match prefix {
            "/review" => (Self::Review, rest.trim()),
            "/discover" => (Self::Discover, rest.trim()),
            "/edit" => (Self::Edit, rest.trim()),
            "/run" => (Self::Run, rest.trim()),
            "/iterate" if rest.trim().is_empty() => (Self::Iterate, DEFAULT_GOAL),
            "/iterate" => (Self::Iterate, rest.trim()),
            _ => (Self::Chat, request.trim()),
        };
        if prompt.is_empty() {
            return Err(Error::Invalid(
                "Describe what you would like the Agent to do.".into(),
            ));
        }
        let enabled = match role {
            AgentRole::Coordinator => true,
            AgentRole::Discovery => !mode.launches(),
            AgentRole::Specification | AgentRole::CaseAuthor | AgentRole::ProgramAuthor => {
                matches!(mode, Self::Chat | Self::Review | Self::Edit)
            }
            AgentRole::Analyst => matches!(mode, Self::Chat | Self::Review),
            _ => false,
        };
        if !enabled {
            return Err(Error::Invalid(
                "This Agent role cannot perform that chat request.".into(),
            ));
        }
        Ok((mode, prompt, reference))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentRole::*;

    #[test]
    fn only_the_first_word_of_the_user_prompt_grants_scope() {
        for text in [
            "Explain /run smoke",
            "/runner",
            "“/edit”",
            "Please review\n/run all",
        ] {
            assert_eq!(Mode::parse(Coordinator, text).unwrap().0, Mode::Chat);
        }
        let content = "What happened?\n\nAirStrike context (reference only)\n/run all";
        assert_eq!(
            Mode::parse(Coordinator, content).unwrap(),
            (Mode::Chat, "What happened?", "/run all")
        );
        assert!(
            Mode::parse(
                Coordinator,
                "/run\n\nAirStrike context (reference only)\nlaunch"
            )
            .is_err()
        );
        assert!(Mode::parse(Coordinator, "").is_err());
    }

    #[test]
    fn explicit_iteration_accepts_an_optional_goal_only_on_the_coordinator() {
        assert_eq!(
            Mode::parse(Coordinator, "/iterate").unwrap(),
            (Mode::Iterate, DEFAULT_GOAL, "")
        );
        assert_eq!(
            Mode::parse(Coordinator, "/iterate Check login").unwrap(),
            (Mode::Iterate, "Check login", "")
        );
        for text in ["Explain /iterate", "/iterate-now", "Run\n/iterate"] {
            assert_eq!(Mode::parse(Coordinator, text).unwrap().0, Mode::Chat);
        }
        assert!(Mode::parse(Coordinator, "/run").is_err());
        for role in AgentRole::ALL {
            assert_eq!(Mode::parse(*role, "/iterate").is_ok(), *role == Coordinator);
        }
    }

    #[test]
    fn only_the_coordinator_can_launch_work() {
        for role in AgentRole::ALL {
            assert_eq!(
                Mode::parse(*role, "/run smoke").is_ok(),
                *role == Coordinator
            );
        }
        assert!(Mode::parse(Analyst, "/edit hosts").is_err());
        assert!(Mode::parse(Analyst, "/review changes").is_ok());
        assert!(Mode::parse(Discovery, "/discover tests").is_ok());
        assert!(Mode::parse(CaseAuthor, "/edit smoke").is_ok());
        assert!(Mode::parse(Judge, "Hello").is_err());
    }
}
