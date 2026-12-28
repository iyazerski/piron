use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use piron_prompt::{IMAGE_TYPES, MAX_IMAGES};
use rustc_hash::FxHashMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent_tools::{self, AgentTool};
use crate::attachments::Attachment;
use crate::engine::{
    ChatInfo, Composer, Config, Delivery, Dialog, Engine, JobRequest, Question, Reply, Status,
};
use piron_git::turns::Counts;
use piron_pi::models::Model;
use piron_pi::transcript::{LATEST, Message, Part, Role, Window};

const DEFAULT_CHATS: usize = 50;
const MAX_CHATS: usize = 500;
const DEFAULT_GROUP_CHATS: usize = 5;
const MAX_MESSAGES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    ListChats,
    ListChatGroups,
    ListProjects,
    ChatView,
    ToolOutput,
    BackgroundJob,
    ChatImage,
    SendMessage,
    EditQueuedMessage,
    DeleteQueuedMessage,
    SteerQueuedMessage,
    ResumeQueue,
    CreateChat,
    InterruptChat,
    TakeOverChat,
    RespondToInput,
    RenameChat,
    MoveChat,
    DeleteChat,
    TurnChanges,
    ChatDetails,
    ChatChanges,
    UndoChanges,
    ListModels,
    SetChatModel,
    ComposerInfo,
    ListSkills,
    SearchFiles,
    DictationStatus,
    StartDictation,
    DictationAudio,
    FinishDictation,
    CancelDictation,
    GetSettings,
    SetSettings,
    AgentToolStatus,
    SetUpAgentTool,
    SetWebAccess,
    CheckAgentToolUpdate,
    UpdateAgentTool,
    ListResources,
    SetResource,
    InstallPackage,
    RemovePackage,
    GetInstructions,
    SaveInstructions,
    LinkInstructions,
    ListMcpServers,
    AddMcpServer,
    SetMcpServer,
    McpSignIn,
    McpSignOut,
    ListAccounts,
    ListCustomProviders,
    SaveCustomProvider,
    RemoveCustomProvider,
    FetchProviderModels,
    AccountQuota,
    SignIn,
    SignInState,
    AnswerSignIn,
    CancelSignIn,
    SignOut,
    GetPhoneLink,
    LinkPhone,
    StopLinkingPhone,
    UnlinkPhone,
    ImportStatus,
    ImportChats,
}

impl Tool {
    /// Allowlist of tools exposed to linked phones: fail closed on new desktop/admin tools.
    pub fn for_phone(self) -> bool {
        matches!(
            self,
            Self::ListChats
                | Self::ListChatGroups
                | Self::ListProjects
                | Self::ChatView
                | Self::ChatImage
                | Self::SendMessage
                | Self::EditQueuedMessage
                | Self::DeleteQueuedMessage
                | Self::SteerQueuedMessage
                | Self::ResumeQueue
                | Self::CreateChat
                | Self::InterruptChat
                | Self::TakeOverChat
                | Self::RespondToInput
                | Self::RenameChat
                | Self::MoveChat
                | Self::DeleteChat
                | Self::TurnChanges
                | Self::ChatDetails
                | Self::ChatChanges
                | Self::ListModels
                | Self::SetChatModel
                | Self::ComposerInfo
                | Self::ListSkills
                | Self::SearchFiles
                | Self::StartDictation
                | Self::DictationAudio
                | Self::FinishDictation
                | Self::CancelDictation
                | Self::GetSettings
        )
    }
}

impl FromStr for Tool {
    type Err = anyhow::Error;

    fn from_str(name: &str) -> Result<Self> {
        serde_json::from_value(Value::String(name.to_owned()))
            .map_err(|_| anyhow!("no tool {name}"))
    }
}

fn ok(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}

pub async fn call(engine: &Engine, tool: Tool, args: Value) -> Result<Value> {
    match tool {
        Tool::ListChats => list_chats(engine, parse(args)?),
        Tool::ListChatGroups => list_chat_groups(engine, parse(args)?),
        Tool::ListProjects => list_projects(engine).await,
        Tool::ChatView => chat_view(engine, parse(args)?).await,
        Tool::ToolOutput => {
            let args: ToolArgs = parse(args)?;
            ok(engine.tool_output(&args.chat, &args.call).await?)
        }
        Tool::BackgroundJob => {
            #[derive(Deserialize)]
            struct Args {
                chat: String,
                request: JobRequest,
            }
            let Args { chat, request } = parse(args)?;
            engine.background_job(&chat, request)
        }
        Tool::ChatImage => {
            let args: ImageArgs = parse(args)?;
            ok(engine.image(&args.chat, &args.message, args.index).await?)
        }
        Tool::SendMessage => send_message(engine, parse(args)?).await,
        Tool::EditQueuedMessage => {
            let args: QueueArgs = parse(args)?;
            engine
                .edit_queued(
                    &args.chat,
                    &args.id,
                    args.text.as_deref().context("text is required")?,
                )
                .await?;
            Ok(json!({}))
        }
        Tool::DeleteQueuedMessage => {
            let args: QueueArgs = parse(args)?;
            engine.delete_queued(&args.chat, &args.id).await?;
            Ok(json!({}))
        }
        Tool::SteerQueuedMessage => {
            let args: QueueArgs = parse(args)?;
            engine.steer_queued(&args.chat, &args.id).await?;
            Ok(json!({}))
        }
        Tool::ResumeQueue => {
            let args: ChatArgs = parse(args)?;
            engine.resume_queue(&args.chat).await?;
            Ok(json!({}))
        }
        Tool::CreateChat => create_chat(engine, parse(args)?).await,
        Tool::InterruptChat => {
            let args: ChatArgs = parse(args)?;
            find(engine, &args.chat)?;
            engine.interrupt(&args.chat).await?;
            Ok(json!({"chatId": args.chat}))
        }
        Tool::TakeOverChat => {
            let args: ChatArgs = parse(args)?;
            engine.take_over(&args.chat).await?;
            Ok(json!({"chatId": args.chat}))
        }
        Tool::RespondToInput => respond_to_input(engine, parse(args)?).await,
        Tool::RenameChat => {
            let args: RenameArgs = parse(args)?;
            engine.rename(&args.chat, &args.title).await?;
            Ok(json!({"chatId": args.chat, "title": args.title.trim()}))
        }
        Tool::MoveChat => {
            let args: MoveArgs = parse(args)?;
            engine.move_chat(&args.chat, &args.project).await?;
            Ok(json!({"chatId": args.chat}))
        }
        Tool::DeleteChat => {
            let args: ChatArgs = parse(args)?;
            engine.delete(&args.chat).await?;
            Ok(json!({"chatId": args.chat}))
        }
        Tool::TurnChanges => turn_changes(engine, parse(args)?).await,
        Tool::ChatDetails => {
            let args: ChatArgs = parse(args)?;
            let (session, changes, composer) = tokio::join!(
                engine.details(&args.chat),
                engine.chat_counts(&args.chat),
                engine.composer(&args.chat)
            );
            let (details, spent, quota) = session?;
            let composer = composer?;
            let (changes, error) = match changes {
                Ok(counts) => (
                    Some(
                        json!({"files": counts.files, "additions": counts.additions, "deletions": counts.deletions}),
                    ),
                    None,
                ),
                Err(error) => (None, Some(format!("{error:#}"))),
            };
            Ok(
                json!({"compactions": details.compactions, "pullRequests": details.pull_requests, "spent": spent, "contextUsage": context_usage(&composer), "quota": quota, "changes": changes, "changesError": error}),
            )
        }
        Tool::ChatChanges => {
            let args: ChatArgs = parse(args)?;
            ok(engine.chat_changes(&args.chat).await?)
        }
        Tool::UndoChanges => undo_changes(engine, parse(args)?).await,
        Tool::ListModels => list_models(engine).await,
        Tool::SetChatModel => {
            let args: SetModelArgs = parse(args)?;
            find(engine, &args.chat)?;
            let composer = engine
                .set_model(&args.chat, args.model.as_deref(), args.reasoning.as_deref())
                .await?;
            Ok(settings(&composer))
        }
        Tool::ComposerInfo => composer_info(engine, parse(args)?).await,
        Tool::SearchFiles => {
            let args: FileSearch = parse(args)?;
            let cwd = match args.chat {
                Some(id) => find(engine, &id)?.cwd,
                None => args.project.context("Choose a project to mention files")?,
            };
            let files = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                piron_git::search_files(&cwd, &args.query),
            )
            .await
            .context("File search timed out")??;
            ok(files)
        }
        Tool::ListSkills => list_skills(engine, parse(args)?).await,
        Tool::DictationStatus => ok(engine.dictation_status()),
        Tool::StartDictation => {
            let args: ChatOrProjectArgs = parse(args)?;
            ok(engine.start_dictation(args.chat, args.project)?)
        }
        Tool::DictationAudio => {
            let args: AudioArgs = parse(args)?;
            ok(engine.dictation_audio(&args.session, args.sequence, args.data)?)
        }
        Tool::FinishDictation => {
            let args: FinishArgs = parse(args)?;
            let text = engine
                .finish_dictation(&args.session, args.sequence, args.sample_rate)
                .await?;
            Ok(json!({"text": text}))
        }
        Tool::CancelDictation => {
            #[derive(Deserialize)]
            struct Cancel {
                session: String,
            }
            let args: Cancel = parse(args)?;
            engine.cancel_dictation(&args.session);
            ok(())
        }
        Tool::GetSettings => ok(engine.settings()),
        Tool::SetSettings => ok(engine.set_settings(parse(args)?).await?),
        Tool::AgentToolStatus => ok(agent_tools::statuses(&engine.agent_tool_context()).await),
        Tool::SetUpAgentTool => {
            let args: AgentToolArgs = parse(args)?;
            ok(engine.set_up_agent_tool(args.tool).await)
        }
        Tool::SetWebAccess => {
            let args: SetWebAccessArgs = parse(args)?;
            ok(engine.set_web_access(args.enabled).await?)
        }
        Tool::CheckAgentToolUpdate => {
            let args: CheckAgentToolUpdateArgs = parse(args)?;
            let ctx = engine.agent_tool_context();
            ok(agent_tools::check_update(args.tool, &ctx, args.force).await)
        }
        Tool::UpdateAgentTool => {
            let args: AgentToolArgs = parse(args)?;
            ok(engine.update_agent_tool(args.tool).await)
        }
        Tool::ListResources => engine.resources(None).await,
        Tool::SetResource => engine.resources(Some(&parse(args)?)).await,
        Tool::InstallPackage => {
            let args: PackageArgs = parse(args)?;
            engine.install_package(&args.source).await
        }
        Tool::RemovePackage => {
            let args: PackageArgs = parse(args)?;
            engine.remove_package(&args.source).await
        }
        Tool::GetInstructions => ok(engine.instructions().await?),
        Tool::SaveInstructions => {
            let args: SaveInstructionsArgs = parse(args)?;
            ok(engine
                .save_instructions(args.content, args.expected)
                .await?)
        }
        Tool::LinkInstructions => {
            let args: LinkInstructionsArgs = parse(args)?;
            ok(engine.link_instructions(args.agent).await?)
        }
        Tool::ListMcpServers => ok(engine.mcp_servers().await?),
        Tool::AddMcpServer => ok(engine.add_mcp_server(parse(args)?).await?),
        Tool::SetMcpServer => {
            let args: SetMcpArgs = parse(args)?;
            ok(engine.set_mcp_server(&args.server, args.enabled).await?)
        }
        Tool::McpSignIn => {
            let args: McpSignInArgs = parse(args)?;
            ok(engine.start_mcp_sign_in(&args.server, args.reauth)?)
        }
        Tool::McpSignOut => {
            let args: McpServerArgs = parse(args)?;
            ok(engine.mcp_sign_out(&args.server).await?)
        }
        Tool::ListAccounts => engine.accounts().await,
        Tool::ListCustomProviders => ok(engine.custom_providers().await?),
        Tool::SaveCustomProvider => ok(engine.save_custom_provider(parse(args)?).await?),
        Tool::RemoveCustomProvider => {
            let args: ProviderArgs = parse(args)?;
            ok(engine.remove_custom_provider(&args.provider).await?)
        }
        Tool::FetchProviderModels => {
            let args: FetchProviderModelsArgs = parse(args)?;
            engine
                .fetch_provider_models(
                    &args.api,
                    &args.base_url,
                    args.api_key.as_deref(),
                    args.auth_header,
                    args.provider.as_deref(),
                )
                .await
        }
        Tool::AccountQuota => engine.account_quota().await,
        Tool::SignIn => {
            let args: SignInArgs = parse(args)?;
            ok(engine.start_sign_in(&args.provider, args.api_key)?)
        }
        Tool::SignInState => {
            let args: SignInTargetArgs = parse(args)?;
            ok(engine.sign_in(args.target).state())
        }
        Tool::AnswerSignIn => {
            let args: AnswerArgs = parse(args)?;
            ok(engine
                .sign_in(args.target)
                .answer(&args.prompt, &args.value)
                .await?)
        }
        Tool::CancelSignIn => {
            let args: AttemptArgs = parse(args)?;
            let sign_in = engine.sign_in(args.target);
            sign_in.cancel(args.attempt);
            ok(sign_in.state())
        }
        Tool::SignOut => {
            let args: ProviderArgs = parse(args)?;
            engine.sign_out(&args.provider).await
        }
        Tool::GetPhoneLink => ok(engine.relay().status()),
        Tool::LinkPhone => {
            let args: LinkArgs = parse(args)?;
            engine.relay().link(engine.clone(), args.relay.as_deref())?;
            ok(engine.relay().status())
        }
        Tool::StopLinkingPhone => {
            engine.relay().stop_pairing();
            ok(engine.relay().status())
        }
        Tool::UnlinkPhone => {
            let args: UnlinkArgs = parse(args)?;
            engine.relay().unlink(&args.phone)?;
            ok(engine.relay().status())
        }
        Tool::ImportStatus => {
            #[derive(Deserialize)]
            struct Args {
                peer: Option<piron_pi::import::Roots>,
            }
            let Args { peer } = parse(args)?;
            let harnesses = engine
                .import_status(peer.map(|roots| roots.into_mapped()).transpose()?)
                .await?;
            Ok(json!({ "harnesses": harnesses }))
        }
        Tool::ImportChats => {
            #[derive(Deserialize)]
            struct Args {
                harness: piron_pi::import::Harness,
                peer: Option<piron_pi::import::Roots>,
                #[serde(default)]
                other: bool,
            }
            let Args {
                harness,
                peer,
                other,
            } = parse(args)?;
            let (report, harnesses) = engine
                .import_chats(
                    harness,
                    peer.map(|roots| roots.into_mapped()).transpose()?,
                    other,
                )
                .await?;
            Ok(json!({ "report": report, "harnesses": harnesses }))
        }
    }
}

pub(crate) fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).context("invalid arguments")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentToolArgs {
    tool: AgentTool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWebAccessArgs {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckAgentToolUpdateArgs {
    tool: AgentTool,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SignInArgs {
    provider: String,
    #[serde(default)]
    api_key: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SignInTargetArgs {
    #[serde(default)]
    pub target: piron_pi::sign_in::Target,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerArgs {
    #[serde(default)]
    target: piron_pi::sign_in::Target,
    prompt: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttemptArgs {
    #[serde(default)]
    target: piron_pi::sign_in::Target,
    attempt: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderArgs {
    provider: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FetchProviderModelsArgs {
    api: String,
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    auth_header: bool,
    #[serde(default)]
    provider: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageArgs {
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveInstructionsArgs {
    content: String,
    /// What the user started editing; None when there was no file.
    expected: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkInstructionsArgs {
    agent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetMcpArgs {
    server: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpSignInArgs {
    server: String,
    #[serde(default)]
    reauth: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpServerArgs {
    server: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkArgs {
    relay: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnlinkArgs {
    phone: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListChatsArgs {
    limit: Option<usize>,
}

fn list_chats(engine: &Engine, args: ListChatsArgs) -> Result<Value> {
    let limit = args.limit.unwrap_or(DEFAULT_CHATS).clamp(1, MAX_CHATS);
    let (total, chats) = engine.chats_top(limit);
    let summaries: Vec<Value> = chats
        .iter()
        .map(|chat| summary(chat, engine.config()))
        .collect();
    Ok(json!({"total": total, "chats": summaries}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListChatGroupsArgs {
    limit: Option<usize>,
    #[serde(default)]
    more: Vec<GroupLimit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupLimit {
    project: Option<PathBuf>,
    limit: usize,
}

fn list_chat_groups(engine: &Engine, args: ListChatGroupsArgs) -> Result<Value> {
    let config = engine.config();
    let default = args
        .limit
        .unwrap_or(DEFAULT_GROUP_CHATS)
        .clamp(1, MAX_CHATS);
    let mut groups: Vec<(Option<PathBuf>, Vec<ChatInfo>)> = Vec::new();
    let mut positions: FxHashMap<Option<PathBuf>, usize> = FxHashMap::default();
    for chat in engine.chats() {
        let project = config.is_project(&chat.cwd).then(|| chat.cwd.clone());
        let at = *positions.entry(project).or_insert_with_key(|project| {
            groups.push((project.clone(), Vec::new()));
            groups.len() - 1
        });
        groups[at].1.push(chat);
    }
    let groups: Vec<Value> = groups
        .iter()
        .map(|(project, chats)| {
            let more = args.more.iter().find(|more| more.project == *project);
            let limit = more.map_or(default, |more| more.limit.clamp(1, MAX_CHATS));
            let page: Vec<Value> = chats
                .iter()
                .take(limit)
                .map(|chat| summary(chat, config))
                .collect();
            json!({
                "project": project.as_deref().map(self::project),
                "total": chats.len(),
                "chats": page,
            })
        })
        .collect();
    Ok(json!({"groups": groups}))
}

async fn list_projects(engine: &Engine) -> Result<Value> {
    let folders = engine.projects();
    let projects: Vec<Value> = tokio::task::spawn_blocking(move || {
        folders
            .iter()
            .map(|path| {
                let mut project = project(path);
                project["git"] = json!(path.join(".git").exists());
                project
            })
            .collect()
    })
    .await?;
    Ok(json!({"projects": projects}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewArgs {
    chat: String,
    limit: Option<usize>,
    /// The message to show from, to the end: the first one shown, so the
    /// page keeps it as new messages come.
    from: Option<String>,
    #[serde(default)]
    earlier: usize,
    /// Include the model's thinking, often most of a page's bytes, which
    /// the phone doesn't show.
    #[serde(default)]
    thinking: bool,
    known: Option<String>,
}

/// Return null `read` when the caller already has this version.
async fn chat_view(engine: &Engine, args: ViewArgs) -> Result<Value> {
    let window = match args.from {
        Some(id) => Window::From {
            id,
            earlier: args.earlier.min(MAX_MESSAGES),
        },
        None => Window::Latest(args.limit.unwrap_or(LATEST).clamp(1, MAX_MESSAGES)),
    };
    let shape = match &window {
        Window::Latest(n) => format!("latest {n}"),
        Window::From { id, earlier } => format!("from {id} {earlier}"),
    };
    let mut view = engine.view(&args.chat, window).await?;
    let version = format!(
        "{}|{}|{}|{}|{shape}",
        view.page.leaf.as_deref().unwrap_or_default(),
        view.revision,
        label(view.chat.status),
        args.thinking,
    );
    let read = if args.known.as_deref() == Some(version.as_str()) {
        None
    } else {
        if !args.thinking {
            strip_thinking(&mut view.page.messages);
        }
        let runs = match engine.run_counts(&args.chat).await {
            Ok(runs) => turn_changes_of(&view.page.messages, &runs, view.latest_turn),
            Err(e) => {
                eprintln!("reading chat {}'s run changes: {e:#}", args.chat);
                Vec::new()
            }
        };
        Some(json!({
            "total": view.page.total,
            "olderRemaining": view.page.older(),
            "pendingInput": view.question.as_ref().map(pending_input),
            "run": view.run,
            "failure": view.failure,
            "queued": view.queued,
            "messages": view.page.messages,
            "turnChanges": runs,
        }))
    };
    Ok(json!({
        "chat": summary(&view.chat, engine.config()),
        "version": version,
        "read": read,
    }))
}

/// Attach a run's diff to its last assistant reply; steering prompts stay in that run.
pub(crate) fn turn_changes_of(
    messages: &[Arc<Message>],
    runs: &BTreeMap<i64, Counts>,
    latest_turn: Option<i64>,
) -> Vec<Value> {
    let starts = |m: &Arc<Message>| {
        m.role == Role::User
            && (runs.contains_key(&m.created_at) || latest_turn == Some(m.created_at))
    };
    let mut out = Vec::new();
    for (i, message) in messages.iter().enumerate() {
        let Some(counts) = runs.get(&message.created_at).filter(|_| starts(message)) else {
            continue;
        };
        if counts.files == 0 {
            continue;
        }
        let end = messages[i + 1..]
            .iter()
            .position(starts)
            .map_or(messages.len(), |n| i + 1 + n);
        let Some(reply) = messages[i..end]
            .iter()
            .rfind(|message| message.role == Role::Assistant)
        else {
            continue;
        };
        out.push(json!({
            "turn": message.created_at.to_string(),
            "after": reply.id,
            "files": counts.files,
            "additions": counts.additions,
            "deletions": counts.deletions,
        }));
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolArgs {
    chat: String,
    call: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageArgs {
    chat: String,
    message: String,
    index: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TurnArgs {
    chat: String,
    turn: String,
}

async fn turn_changes(engine: &Engine, args: TurnArgs) -> Result<Value> {
    find(engine, &args.chat)?;
    let key = args
        .turn
        .parse()
        .with_context(|| format!("no run {}", args.turn))?;
    match engine.run_changes(&args.chat, key).await? {
        Some(diff) => Ok(json!(diff)),
        None => bail!("this run's changes weren't kept"),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UndoArgs {
    chat: String,
    #[serde(default)]
    turn: Option<String>,
}

async fn undo_changes(engine: &Engine, args: UndoArgs) -> Result<Value> {
    find(engine, &args.chat)?;
    let key = args
        .turn
        .as_deref()
        .map(|turn| turn.parse().with_context(|| format!("no run {turn}")))
        .transpose()?;
    let files = engine.undo_changes(&args.chat, key).await?;
    Ok(json!({ "chatId": args.chat, "files": files }))
}

async fn list_models(engine: &Engine) -> Result<Value> {
    let available = engine.models().await?;
    let picked = engine.settings().chat_models;
    let models: Vec<Value> = available
        .models
        .iter()
        .map(|m| {
            let mut out = model(m);
            let configured =
                (available.default.as_ref() == Some(&m.id)).then_some(&available.reasoning);
            let fallback = configured
                .filter(|level| m.levels.contains(level))
                .or_else(|| m.levels.iter().find(|level| *level == "medium"))
                .or_else(|| m.levels.first());
            out["defaultReasoning"] = json!(fallback);
            if !picked.is_empty() && !picked.contains(&m.id) {
                out["hidden"] = json!(true);
            }
            out
        })
        .collect();
    Ok(
        json!({"models": models, "default": available.default, "defaultReasoning": available.reasoning}),
    )
}

fn model(model: &Model) -> Value {
    json!({"id": model.id, "label": model.name, "reasoningLevels": model.levels})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetModelArgs {
    chat: String,
    model: Option<String>,
    reasoning: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatOrProjectArgs {
    chat: Option<String>,
    project: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSearch {
    chat: Option<String>,
    project: Option<PathBuf>,
    query: String,
}

async fn composer_info(engine: &Engine, args: ChatOrProjectArgs) -> Result<Value> {
    let (cwd, composer) = match &args.chat {
        Some(id) => {
            let chat = find(engine, id)?;
            (Some(chat.cwd), Some(engine.composer(id).await?))
        }
        None => (args.project, None),
    };
    let checkout = match &cwd {
        Some(cwd) => piron_git::checkout(cwd).await,
        None => None,
    };
    let mut answer = composer.as_ref().map_or_else(|| json!({}), settings);
    answer["checkout"] = json!(checkout.as_ref().map(|checkout| {
        if checkout.worktree {
            "worktree"
        } else {
            "local"
        }
    }));
    answer["branch"] = json!(checkout.and_then(|checkout| checkout.branch));
    Ok(answer)
}

async fn list_skills(engine: &Engine, args: ChatOrProjectArgs) -> Result<Value> {
    let skills = match &args.chat {
        Some(id) => engine.skills(id).await?,
        None => engine.skills_in(args.project.as_deref()).await?,
    };
    let skills: Vec<Value> = skills
        .iter()
        .map(|skill| {
            json!({"name": skill.name, "description": skill.description, "ref": skill.reference(), "path": skill.path})
        })
        .collect();
    Ok(json!({"skills": skills}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AudioArgs {
    session: String,
    sequence: usize,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct FinishArgs {
    session: String,
    sequence: usize,
    sample_rate: Option<u32>,
}

fn context_usage(composer: &Composer) -> Value {
    json!({
        "tokens": composer.context_tokens,
        "window": composer.context_window,
    })
}

fn settings(composer: &Composer) -> Value {
    json!({
        "model": composer.model,
        "reasoning": composer.thinking,
        "contextUsage": context_usage(composer),
        "spent": composer.spent,
    })
}

pub(crate) fn strip_thinking(messages: &mut [Arc<Message>]) {
    for message in messages {
        if message
            .parts
            .iter()
            .any(|part| matches!(part, Part::Thinking { .. }))
        {
            Arc::make_mut(message)
                .parts
                .retain(|part| !matches!(part, Part::Thinking { .. }));
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueueArgs {
    chat: String,
    id: String,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendArgs {
    chat: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: Vec<Attachment>,
}

async fn send_message(engine: &Engine, args: SendArgs) -> Result<Value> {
    let text = args.text.trim();
    let images = checked(args.images)?;
    if text.is_empty() && images.is_empty() {
        bail!("the message is empty");
    }
    find(engine, &args.chat)?;
    let (delivery, text) = engine.send(&args.chat, text, images).await?;
    Ok(json!({"chatId": args.chat, "delivery": delivery_name(delivery), "text": text}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateChatArgs {
    project: Option<PathBuf>,
    prompt: Option<String>,
    #[serde(default)]
    images: Vec<Attachment>,
    model: Option<String>,
    reasoning: Option<String>,
}

/// Return sendError after partial creation; retrying the whole call would duplicate the chat.
async fn create_chat(engine: &Engine, args: CreateChatArgs) -> Result<Value> {
    let images = checked(args.images)?;
    let cwd = match &args.project {
        Some(project) => project.clone(),
        None => {
            let day = chrono::Local::now().format("%Y-%m-%d");
            let tag = &uuid::Uuid::new_v4().simple().to_string()[..8];
            let cwd = engine.config().scratch_dir().join(format!("{day}-{tag}"));
            std::fs::create_dir_all(&cwd).with_context(|| format!("creating {}", cwd.display()))?;
            cwd
        }
    };
    let id = match engine.create(&cwd).await {
        Ok(id) => id,
        Err(e) => {
            if args.project.is_none() {
                drop(std::fs::remove_dir(&cwd));
            }
            return Err(e);
        }
    };
    let prompt = args.prompt.as_deref().map_or("", str::trim);
    let mut answer = json!({
        "chatId": id,
        "project": args.project.as_deref().map(project),
        "text": prompt,
    });
    if args.model.is_some() || args.reasoning.is_some() {
        let (model, reasoning) = (args.model.as_deref(), args.reasoning.as_deref());
        if let Err(e) = engine.set_model(&id, model, reasoning).await {
            answer["sendError"] = json!(format!("setting the model: {e:#}"));
            return Ok(answer);
        }
    }
    if !prompt.is_empty() || !images.is_empty() {
        match engine.send(&id, prompt, images).await {
            Ok((delivery, text)) => {
                answer["delivery"] = json!(delivery_name(delivery));
                answer["text"] = json!(text);
            }
            Err(e) => answer["sendError"] = json!(format!("{e:#}")),
        }
    }
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatArgs {
    chat: String,
}

pub(crate) fn pending_input(question: &Question) -> Value {
    let dialog = match question.dialog {
        Dialog::Select => "select",
        Dialog::Confirm => "confirm",
        Dialog::Input => "input",
        Dialog::Editor => "editor",
    };
    json!({
        "id": question.id,
        "dialog": dialog,
        "title": question.title,
        "message": question.message,
        "options": question.options,
        "prefill": question.prefill,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RespondArgs {
    chat: String,
    /// The dialog's `id`, so an answer can't land on a newer one.
    id: String,
    value: Option<String>,
    confirmed: Option<bool>,
}

async fn respond_to_input(engine: &Engine, args: RespondArgs) -> Result<Value> {
    let question = engine
        .question(&args.chat)
        .filter(|q| q.id == args.id)
        .context("this chat has no such open question")?;
    let reply = match (question.dialog, args.value, args.confirmed) {
        (Dialog::Confirm, None, Some(yes)) => Reply::Confirmed(yes),
        (Dialog::Confirm, ..) => bail!("a confirm takes `confirmed`"),
        (Dialog::Select, Some(value), None) if question.options.contains(&value) => {
            Reply::Value(value)
        }
        (Dialog::Select, ..) => bail!("pick one of the options"),
        (Dialog::Input | Dialog::Editor, Some(value), None) => Reply::Value(value),
        (Dialog::Input | Dialog::Editor, ..) => bail!("this dialog takes a `value`"),
    };
    engine.respond(&args.chat, &question.id, reply).await?;
    Ok(json!({"chatId": args.chat}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameArgs {
    chat: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    chat: String,
    project: PathBuf,
}

fn find(engine: &Engine, id: &str) -> Result<ChatInfo> {
    engine.chat(id).with_context(|| format!("no chat {id}"))
}

pub(crate) fn summary(chat: &ChatInfo, config: &Config) -> Value {
    let summary = chat.summary.as_ref();
    json!({
        "id": chat.id,
        "title": chat.title,
        "project": config.is_project(&chat.cwd).then(|| project(&chat.cwd)),
        "cwd": chat.cwd,
        "model": summary.and_then(|s| s.model.as_deref()),
        "reasoning": summary.and_then(|s| s.thinking.as_deref()),
        "status": label(chat.status),
        "openElsewhere": chat.elsewhere,
        "lastMessageAt": summary.and_then(|s| s.last_activity),
        "lastMessagePreview": summary.and_then(|s| s.last_prompt.as_deref()),
        "firstPrompt": summary.and_then(|s| s.first_prompt.as_deref()),
        "createdAt": chat.created,
    })
}

fn project(path: &Path) -> Value {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    json!({"id": path, "name": name, "path": path})
}

fn checked(images: Vec<Attachment>) -> Result<Vec<Attachment>> {
    if images.len() > MAX_IMAGES {
        bail!("a message takes at most {MAX_IMAGES} images");
    }
    if let Some(image) = images
        .iter()
        .find(|image| !IMAGE_TYPES.contains(&image.image.mime_type.as_str()))
    {
        bail!("models don't take {} images", image.image.mime_type);
    }
    Ok(images)
}

fn delivery_name(delivery: Delivery) -> &'static str {
    match delivery {
        Delivery::Started => "run",
        Delivery::Queued => "queued",
        Delivery::Handled => "handled",
    }
}

fn label(status: Status) -> &'static str {
    match status {
        Status::Idle => "idle",
        Status::Working => "working",
        Status::AwaitingInput => "awaitingInput",
        Status::Failed => "errored",
        Status::Interrupted => "interrupted",
    }
}
