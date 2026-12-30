use super::*;

pub fn can_chat(role: AgentRole) -> bool {
    matches!(
        role,
        AgentRole::Coordinator
            | AgentRole::Discovery
            | AgentRole::Specification
            | AgentRole::CaseAuthor
            | AgentRole::ProgramAuthor
            | AgentRole::Analyst
    )
}

impl Context<'_> {
    pub fn programs(&self) -> Sheet {
        let mut page = Sheet::new(
            Workspace::Programs.label(),
            "Core is read-only. Clone a default into this Target to customize it.",
            "No catalog loaded yet.",
        );
        page.action('z', "Revisions", Cmd::Go(Page::Revisions));
        let catalog = &self.session.catalog;
        for role in catalog.roles.iter().filter(|r| r.ownership != "agent") {
            let mut row = Row::new(format!("catalog-{}", role.key), &role.name, &role.kind)
                .badge(Tone::Muted, &role.ownership)
                .detail(format!(
                    "{}\n\nRole  {}\nCaller  {}\nDigest  {}\n\n{}",
                    role.description, role.key, role.caller, role.digest, role.content
                ))
                .open("Read", Cmd::Inspect);
            if role.ownership == "default"
                || (role.ownership == "target" && role.kind == "recovery")
            {
                row = row.button(self.operator(Button::new(
                    'y',
                    "Clone into Target",
                    Cmd::CloneProgram(role.key.clone()),
                )));
            } else if role.kind == "script" {
                row = row.action(
                    'a',
                    "Test case definitions",
                    Cmd::Go(Page::Collection(Section::Cases)),
                );
            }
            page.push(row);
            for program in self
                .detail
                .definition
                .programs
                .iter()
                .filter(|p| p.parent == role.key)
            {
                page.push(self.program(program, Some(role)));
            }
        }
        for program in self.detail.definition.programs.iter().filter(|p| {
            !catalog
                .roles
                .iter()
                .any(|r| r.key == p.parent && r.ownership != "agent")
        }) {
            page.push(self.program(program, None));
        }
        page
    }

    fn program(&self, program: &Program, origin: Option<&ProgramRole>) -> Row {
        let mut row = self.record(
            Section::Programs,
            &program.key,
            &program.name,
            inventory::provenance(program.origin, format!("Target · {}", program.kind)),
            program,
        );
        row.id = format!("target-{}", program.key);
        row.title.insert_str(0, "  ↳ ");
        let effect = match program.kind {
            ProgramKind::Collector => "Checks the presence of required evidence.",
            ProgramKind::Parser => {
                "Affects structured observations. Select this key in the step's parser field."
            }
            ProgramKind::Renderer => "Changes report presentation. Recorded verdicts stay fixed.",
            ProgramKind::Recovery => "Sets safe retry limits for explicitly named test cases.",
        };
        let base = origin
            .map(|r| r.content.as_str())
            .or_else(|| {
                self.detail
                    .definition
                    .programs
                    .iter()
                    .find(|p| p.key == program.parent)
                    .map(|p| p.content.as_str())
            })
            .unwrap_or("No parent content");
        let text = format!(
            "{effect}\n\nTarget content\n{}\n\nParent Program  {}\n{base}",
            program.content, program.parent
        );
        let (tone, status) = if program.active {
            (Tone::Good, "Active")
        } else {
            (Tone::Muted, "Inactive")
        };
        row.badge(tone, status).detail(text)
    }

    pub fn agents(&self) -> Sheet {
        let mut page = Sheet::new(
            "Agents",
            "Select a configured role to inspect its thread or choose its exact provider settings.",
            "No roles loaded yet.",
        );
        page.actions.push(self.operator(Button::new(
            'a',
            "Add Agent",
            Cmd::Add(Section::Agents, None),
        )));
        page.action('b', "Provider health", Cmd::Go(Page::Models(None)));
        page.action('g', "Activity", Cmd::Go(Page::Events));
        for role in AgentRole::ALL {
            let manifest = self
                .session
                .catalog
                .roles
                .iter()
                .find(|r| r.ownership == "agent" && r.key == role.to_string());
            let agents = self
                .detail
                .definition
                .agents
                .iter()
                .filter(|a| a.role == *role)
                .collect::<Vec<_>>();
            for agent in &agents {
                let mut row = self.record(
                    Section::Agents,
                    &agent.key,
                    &agent.name,
                    agent.role.to_string(),
                    agent,
                );
                let provider = self
                    .store
                    .providers
                    .iter()
                    .find(|p| p.provider == agent.provider);
                let (tone, label) = if agent.disabled {
                    (Tone::Muted, "Suspended")
                } else if provider.is_some_and(|p| !p.available) {
                    (Tone::Warn, "Offline")
                } else {
                    (Tone::Accent, "Configured")
                };
                row = row.badge(tone, label);
                row.detail = format!(
                    "{} · {} · {}\nRole  {}\n{}\n\nThread key  {}\nInstructions\n{}",
                    agent.provider,
                    agent.model,
                    agent.effort,
                    agent.role,
                    manifest.map_or("", |m| m.description.as_str()),
                    agent.key,
                    agent.instructions
                );
                if can_chat(agent.role) {
                    row.actions[0] = Button::new('\n', "Chat", Cmd::Chat(agent.key.clone()));
                }
                row.actions.insert(
                    1,
                    Button::new(
                        'v',
                        "Select model",
                        Cmd::Go(Page::Models(Some(agent.key.clone()))),
                    ),
                );
                page.push(row);
            }
            let mut seed = Section::Agents.blank();
            seed["role"] = serde_json::json!(role);
            let description = manifest.map_or("Role", |r| r.description.as_str());
            let name = manifest.map_or_else(|| role.to_string(), |r| r.name.clone());
            page.push(
                Row::new(
                    format!("role-{role}"),
                    name,
                    quantity(agents.len(), "instance"),
                )
                .badge(Tone::Muted, "Role")
                .detail(description)
                .button(self.operator(Button::new(
                    '\n',
                    "Configure",
                    Cmd::Add(Section::Agents, Some(seed)),
                ))),
            );
        }
        page
    }

    pub fn models(&self, agent: Option<&str>) -> Sheet {
        let mut page = Sheet::new(
            agent.map_or_else(
                || "Provider health".into(),
                |key| format!("Choose model · {key}"),
            ),
            "Detected models and supported efforts · r refreshes provider catalogs",
            "No provider data yet. Refresh to retry.",
        );
        for provider in &self.store.providers {
            let (tone, status) = if provider.available {
                (Tone::Good, "Available")
            } else {
                (Tone::Warn, "Offline")
            };
            page.push(
                Row::new(
                    provider.provider,
                    provider.provider.to_string(),
                    &provider.version,
                )
                .badge(tone, status)
                .detail(&provider.message)
                .open("Read", Cmd::Inspect),
            );
            for model in &provider.models {
                let mut efforts = model.efforts.clone();
                if efforts.is_empty() {
                    efforts.push(model.default_effort.clone().unwrap_or_default());
                }
                for effort in efforts {
                    let key = format!("{}/{}/{}", provider.provider, model.id, effort);
                    let mut row = Row::new(
                        key,
                        name(&model.id, &model.name),
                        provider.provider.to_string(),
                    )
                    .badge(
                        Tone::Accent,
                        if effort.is_empty() {
                            "Default"
                        } else {
                            &effort
                        },
                    )
                    .detail(json(model));
                    if let Some(agent) = agent {
                        row = row.button(
                            self.operator(
                                Button::new(
                                    '\n',
                                    "Choose for Agent",
                                    Cmd::Model(
                                        agent.to_owned(),
                                        provider.provider,
                                        model.id.clone(),
                                        effort,
                                    ),
                                )
                                .require(provider.available, "Provider offline"),
                            ),
                        );
                    }
                    page.push(row);
                }
            }
        }
        page
    }

    pub fn chat_agents(&self) -> Sheet {
        let mut choices = Sheet::new(
            "Choose a chat Agent",
            "Enter selects · Esc returns",
            "Configure a chat Agent in workspace 8.",
        );
        for agent in self
            .detail
            .definition
            .agents
            .iter()
            .filter(|a| can_chat(a.role))
        {
            choices.push(
                Row::new(
                    &agent.key,
                    name(&agent.key, &agent.name),
                    agent.role.to_string(),
                )
                .badge(
                    if agent.disabled {
                        Tone::Muted
                    } else {
                        Tone::Accent
                    },
                    if agent.disabled {
                        "Suspended"
                    } else {
                        agent.model.as_str()
                    },
                )
                .open("Select", Cmd::Chat(agent.key.clone())),
            );
        }
        choices
    }

    pub fn chat(&self, key: &str) -> Sheet {
        let Some(agent) = self
            .detail
            .definition
            .agents
            .iter()
            .find(|a| a.key == key && can_chat(a.role))
        else {
            let mut page = Sheet::new(
                "Chat",
                "",
                "Press b to choose a chat Agent or 8 to configure one.",
            );
            page.action('b', "Choose Agent", Cmd::ChooseAgent);
            return page;
        };
        let mut page = Sheet::new(
            format!("Chat · {}", name(key, &agent.name)),
            format!(
                "{} · {} · {} · {}{}",
                agent.role,
                agent.provider,
                agent.model,
                agent.effort,
                if agent.disabled { " · Suspended" } else { "" }
            ),
            "Press a to ask about the selection. Ask a Coordinator to turn it on or off, then review the change.",
        );
        let compose = |keycode, label: &str, text: &str| {
            self.operator(
                Button::new(
                    keycode,
                    label,
                    Cmd::Compose(key.to_owned(), text.to_owned()),
                )
                .require(!agent.disabled, "Enable this Agent first"),
            )
        };
        page.actions.push(compose('a', "Compose", ""));
        page.actions
            .push(compose('v', "Request review", "/review "));
        page.action('b', "Choose Agent", Cmd::ChooseAgent);
        if matches!(agent.role, AgentRole::Coordinator | AgentRole::Discovery) {
            page.actions.push(compose('d', "Discover", "/discover "));
        }
        if agent.role != AgentRole::Analyst {
            page.actions.push(compose('e', "Request edit", "/edit "));
        }
        if agent.role == AgentRole::Coordinator {
            page.actions.push(compose('s', "Request run", "/run "));
            page.actions
                .push(compose('w', "Run and refine", "/iterate "));
            page.actions
                .push(compose('A', "Draft approval", "/approve behavior "));
        }
        let messages = self.store.messages.get(key);
        let active = messages.is_some_and(|items| items.iter().any(|m| m.status.active()));
        page.actions.push(
            self.operator(
                Button::new('x', "Interrupt turn", Cmd::Interrupt(key.into()))
                    .require(active, "No active turn"),
            ),
        );
        for message in messages.into_iter().flatten() {
            let tone = match message.status {
                MessageStatus::Failed | MessageStatus::Uncertain => Tone::Warn,
                MessageStatus::Queued | MessageStatus::Running => Tone::Live,
                _ => Tone::Muted,
            };
            let who = match message.role {
                MessageRole::User
                    if self
                        .session
                        .me
                        .as_ref()
                        .is_some_and(|me| me.id == message.actor) =>
                {
                    "You"
                }
                MessageRole::User => "User",
                MessageRole::Assistant => key,
                MessageRole::System => "System",
            };
            let model = [message.model.as_str(), message.effort.as_str()]
                .into_iter()
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut body = vec![message.content.as_str(), message.error.as_str(), &model];
            let timestamp = message.created_at.to_string();
            body.push(&timestamp);
            let actor = format!("User  {}", message.actor);
            if message.role == MessageRole::User {
                body.push(&actor);
            }
            body.retain(|part| !part.is_empty());
            page.push(
                Row::new(
                    message.id,
                    format!("{} {who}", message.created_at.format("%H:%M")),
                    "",
                )
                .excerpt(&message.content)
                .badge(tone, message.status.to_string())
                .detail(body.join("\n\n"))
                .open("Read", Cmd::Inspect),
            );
        }
        page
    }

    pub fn incidents(&self) -> Sheet {
        let mut page = Sheet::new(
            "Incidents",
            "Open a timeline to inspect impact, approvals and verification.",
            "No recorded incidents.",
        );
        for incident in &self.store.incidents {
            let tone = match incident.status {
                IncidentStatus::Dismissed | IncidentStatus::Resolved => Tone::Muted,
                IncidentStatus::Investigating => Tone::Live,
                _ => Tone::Warn,
            };
            page.push(
                Row::new(
                    incident.id,
                    &incident.title,
                    incident.updated_at.format("%F %T UTC").to_string(),
                )
                .badge(tone, incident.status.to_string())
                .detail(&incident.detail)
                .open("Timeline", Cmd::Go(Page::Incident(incident.id))),
            );
        }
        page
    }

    pub fn incident(&self, id: Uuid) -> Sheet {
        let mut page = Sheet::new("Incident", "", "This incident is unavailable.");
        let Some(incident) = self.store.incidents.iter().find(|i| i.id == id) else {
            return page;
        };
        page.title = format!("{} · r{}", incident.title, incident.revision);
        page.subtitle = format!(
            "{} · Run {} · {}",
            incident.status,
            short(incident.run_id),
            incident.id
        );
        if !incident.proposal.is_empty() {
            page.push(
                Row::new(
                    "proposal",
                    "Exact proposal",
                    format!("Incident r{}", incident.revision),
                )
                .badge(Tone::Warn, incident.status.to_string())
                .detail(&incident.proposal)
                .open("Read", Cmd::Inspect),
            );
        }
        page.push(
            Row::new("incident", "Impact and verification", &incident.title)
                .detail(format!("{}\n\n{}", incident.detail, incident.resolution))
                .open("Run", Cmd::Go(Page::Run(incident.run_id))),
        );
        for (i, item) in incident.actions.iter().enumerate() {
            page.push(
                Row::new(
                    i,
                    format!("{} · {}", item.command, item.actor),
                    item.created_at.format("%F %T UTC").to_string(),
                )
                .detail(format!(
                    "{}\n\nTarget r{}\nDigest  {}\nRequest  {}",
                    item.note,
                    item.target_revision,
                    item.digest,
                    item.request_id
                        .map_or_else(|| "None".to_owned(), |rid| rid.to_string())
                ))
                .open("Read", Cmd::Inspect),
            );
        }
        if let Some(job) = incident.job_id {
            page.action('J', "Job", Cmd::Go(Page::Job(incident.run_id, job)));
        }
        page.actions.push(self.coordinator_draft(
            'C',
            "Ask Coordinator",
            format!("Review incident {} at revision {}. ", id, incident.revision),
        ));
        let open = matches!(
            incident.status,
            IncidentStatus::Open | IncidentStatus::Investigating
        );
        let pending = incident.status == IncidentStatus::AwaitingApproval;
        let closable = open || incident.status == IncidentStatus::Approved;
        for (key, command, label, available, owner) in [
            ('a', IncidentCommand::Note, "Add note", true, false),
            ('v', IncidentCommand::Investigate, "Ask Solver", open, false),
            (
                'p',
                IncidentCommand::Propose,
                "Propose recovery",
                open,
                false,
            ),
            (
                'A',
                IncidentCommand::Approve,
                "Approve proposal",
                pending,
                true,
            ),
            ('D', IncidentCommand::Deny, "Deny proposal", pending, true),
            (
                'V',
                IncidentCommand::Resolve,
                "Verify and resolve",
                closable,
                true,
            ),
            ('X', IncidentCommand::Dismiss, "Dismiss", closable, true),
            ('b', IncidentCommand::Review, "Ask Reviewer", true, false),
        ] {
            let mut button = Button::new(key, label, Cmd::Decide(id, command))
                .require(available, "Unavailable in this incident state");
            if owner {
                button = self.owner(button);
            }
            page.actions.push(self.operator(button));
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_labels_only_the_signed_in_principals_own_messages_as_you() {
        let user = Me {
            id: Uuid::new_v4(),
            ..Default::default()
        };
        let mut detail = TargetDetail::default();
        detail.definition.agents.push(Agent {
            key: "chat".into(),
            role: AgentRole::Coordinator,
            ..Default::default()
        });
        let mut store = Store::default();
        let actors = [user.id, Uuid::new_v4()];
        store.messages.insert(
            "chat".into(),
            actors
                .into_iter()
                .map(|actor| Message {
                    actor,
                    role: MessageRole::User,
                    content: "Please review".into(),
                    ..Default::default()
                })
                .collect(),
        );
        let session = Session {
            me: Some(user),
            ..Default::default()
        };
        let page = Context {
            session: &session,
            store: &store,
            detail: &detail,
        }
        .chat("chat");
        assert!(page.rows[0].title.ends_with(" You"));
        assert!(page.rows[1].title.ends_with(" User"));
        for (row, actor) in page.rows.iter().zip(actors) {
            assert!(row.detail.contains(&actor.to_string()));
            assert!(!row.detail.contains(" · "));
        }
    }

    #[test]
    fn core_has_no_clone_action_and_non_chat_roles_have_no_chat() {
        let mut session = Session::default();
        session.catalog.roles.push(ProgramRole {
            key: "executor".into(),
            ownership: "core".into(),
            ..ProgramRole::default()
        });
        let store = Store::default();
        let detail = TargetDetail::default();
        let ctx = Context {
            session: &session,
            store: &store,
            detail: &detail,
        };
        assert!(ctx.programs().rows[0].actions.iter().all(|b| b.key != 'y'));
        assert!(can_chat(AgentRole::Coordinator));
        assert!(!can_chat(AgentRole::Solver));
        assert!(!can_chat(AgentRole::Judge));
    }

    #[test]
    fn decision_requires_pending_proposal_and_owner_access() {
        let session = Session::default();
        let mut store = Store::default();
        let mut detail = TargetDetail::default();
        let id = Uuid::new_v4();
        store.incidents.push(Incident {
            id,
            status: IncidentStatus::AwaitingApproval,
            proposal: "Specific action".into(),
            ..Incident::default()
        });
        for access in [Access::Viewer, Access::Operator, Access::Owner] {
            detail.target.access = access;
            let ctx = Context {
                session: &session,
                store: &store,
                detail: &detail,
            };
            let page = ctx.incident(id);
            assert_eq!(page.rows[0].detail, "Specific action");
            let approve = page.actions.iter().find(|a| a.key == 'A').unwrap();
            assert_eq!(approve.disabled.is_none(), access == Access::Owner);
        }
    }
}
