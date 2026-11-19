//! The command registry, the keymap that runs its commands from the keyboard (ADR 0007), and
//! the command palette (Ctrl+Shift+P, docs/ATOMACODE_DESIGN.md §4.20). One table feeds both,
//! so a command added here is reachable from the keyboard and from the palette.

use std::path::{Path, PathBuf};

use egui::{
    Align2, Color32, Event, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, RichText, Sense,
    Stroke, TextEdit, pos2, vec2,
};
use serde::Deserialize;

use crate::index::FileIndex;
use crate::paint::{self, FileGlyph};
use crate::settings::{Problem, toml_problem};
use crate::theme;

/// Everything the app can be asked to do from a shortcut or the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Palette,
    OpenFolder,
    Save,
    SaveAll,
    CloseTab,
    NextTab,
    PrevTab,
    Find,
    Replace,
    FindNext,
    FindPrev,
    ToggleSide,
    ToggleOutput,
    FocusTree,
    ShowFiles,
    ShowInstances,
    FocusOutput,
    NextLocation,
    PrevLocation,
    TrustFolder,
    OpenSettings,
    /// The user's `settings.toml` in the editor; `OpenSettings` is the window (ADR 0023).
    OpenSettingsFile,
    OpenWorkspaceSettings,
    OpenKeymap,
    ShowSearch,
    GoToFile,
    GoToLine,
    /// Back to where a jump left from, and forward again (§7).
    NavigateBack,
    NavigateForward,
    ToggleAgentPanel,
    ShowProblems,
    RestartLanguageServer,
    DownloadDefinitions,
    TriggerSuggest,
    ShowHover,
    GoToDefinition,
    FindReferences,
    FormatDocument,
    GoToSymbol,
    GoToWorkspaceSymbol,
    Rename,
    CodeActions,
    FoldAll,
    UnfoldAll,
    /// The code view's own editing actions (§4.32): the Edit menu and the palette run them
    /// there. Their keys stay the view's, so they keep working in every text field.
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// Shift+Alt+A: wraps the selection in the file's block comment, or unwraps it (§4.29).
    ToggleBlockComment,
    RecentTab,
    RecentTabBack,
    ShowTerminal,
    NewTerminal,
    KillTerminal,
    ShowSourceControl,
    StageHunk,
    DiscardHunk,
    GitFetch,
    GitPull,
    GitPush,
    SwitchBranch,
    BlameLine,
    DiffHead,
    /// A conflicted file's blocks (§4.31): keep a side or both, and move between them.
    AcceptCurrent,
    AcceptIncoming,
    AcceptBoth,
    NextConflict,
    PrevConflict,
    /// Pick one of the agent's slash commands (M11).
    AgentSlash,
    /// Pick a task to run (M12).
    RunTask,
    /// Ctrl+Shift+B: the default task, else the task list.
    RunBuildTask,
    /// F5: the folder's run task, else the open file with its interpreter (ADR 0021).
    Run,
    /// The test runner (ADR 0021 decision 6): the test at the caret, the open file's tests,
    /// and all the folder's tests.
    TestAtCaret,
    TestFile,
    TestAll,
    /// The debugger (ADR 0021 decision 7).
    DebugStart,
    DebugStop,
    DebugStepOver,
    DebugStepIn,
    DebugStepOut,
    ToggleBreakpoint,
    /// §4.32: files, tabs and the window.
    NewFile,
    NewFolder,
    OpenFile,
    SaveAs,
    CloseOtherTabs,
    CloseAllTabs,
    /// Renames the active file (in the Files tree); F2 there.
    RenameFile,
    RevealInFiles,
    RevealInOs,
    CopyPath,
    CopyRelativePath,
    Quit,
    /// ADR 0020: unpack a `.vsix` file into the extensions folder.
    InstallVsix,
    ShowExtensions,
    /// The help pages built into the program (§4.32), in the place of the code.
    HelpGettingStarted,
    HelpUserGuide,
}

/// The menu bar (§4.32): each menu's title and its commands, `None` for a separator. The
/// items take their titles and shortcuts from the registry and the keymap.
pub const MENUS: &[(&str, &[Option<Command>])] = {
    use Command::*;
    &[
        (
            "File",
            &[
                Some(NewFile),
                Some(NewFolder),
                None,
                Some(OpenFile),
                Some(OpenFolder),
                None,
                Some(Save),
                Some(SaveAs),
                Some(SaveAll),
                None,
                Some(CloseTab),
                Some(CloseOtherTabs),
                Some(CloseAllTabs),
                None,
                Some(RenameFile),
                Some(RevealInFiles),
                Some(RevealInOs),
                Some(CopyPath),
                Some(CopyRelativePath),
                None,
                Some(OpenSettings),
                Some(OpenSettingsFile),
                Some(OpenWorkspaceSettings),
                Some(TrustFolder),
                Some(InstallVsix),
                None,
                Some(Quit),
            ],
        ),
        (
            "Edit",
            &[
                Some(Undo),
                Some(Redo),
                None,
                Some(Cut),
                Some(Copy),
                Some(Paste),
                Some(SelectAll),
                None,
                Some(Find),
                Some(Replace),
                Some(FindNext),
                Some(FindPrev),
                Some(ShowSearch),
                None,
                Some(TriggerSuggest),
                Some(ShowHover),
                Some(Rename),
                Some(CodeActions),
                Some(FormatDocument),
                Some(ToggleBlockComment),
                None,
                Some(FoldAll),
                Some(UnfoldAll),
            ],
        ),
        (
            "View",
            &[
                Some(Palette),
                None,
                Some(ToggleSide),
                Some(ToggleOutput),
                Some(ToggleAgentPanel),
                None,
                Some(ShowFiles),
                Some(ShowInstances),
                Some(ShowSearch),
                Some(ShowSourceControl),
                Some(ShowExtensions),
                None,
                Some(ShowProblems),
                Some(FocusOutput),
                Some(ShowTerminal),
            ],
        ),
        (
            "Go",
            &[
                Some(NavigateBack),
                Some(NavigateForward),
                None,
                Some(GoToFile),
                Some(GoToLine),
                Some(GoToSymbol),
                Some(GoToWorkspaceSymbol),
                None,
                Some(GoToDefinition),
                Some(FindReferences),
                None,
                Some(NextTab),
                Some(PrevTab),
                Some(RecentTab),
                None,
                Some(NextLocation),
                Some(PrevLocation),
            ],
        ),
        (
            "Run",
            &[
                Some(Run),
                Some(RunBuildTask),
                Some(RunTask),
                None,
                Some(TestAtCaret),
                Some(TestFile),
                Some(TestAll),
                None,
                Some(DebugStart),
                Some(DebugStop),
                Some(DebugStepOver),
                Some(DebugStepIn),
                Some(DebugStepOut),
                Some(ToggleBreakpoint),
                None,
                Some(NewTerminal),
                Some(KillTerminal),
            ],
        ),
        (
            "Git",
            &[
                Some(ShowSourceControl),
                Some(SwitchBranch),
                None,
                Some(StageHunk),
                Some(DiscardHunk),
                None,
                Some(AcceptCurrent),
                Some(AcceptIncoming),
                Some(AcceptBoth),
                Some(NextConflict),
                Some(PrevConflict),
                None,
                Some(GitFetch),
                Some(GitPull),
                Some(GitPush),
                None,
                Some(BlameLine),
                Some(DiffHead),
            ],
        ),
        ("Agent", &[Some(ToggleAgentPanel), Some(AgentSlash)]),
        (
            "Help",
            &[
                Some(HelpGettingStarted),
                Some(HelpUserGuide),
                Some(OpenKeymap),
                None,
                Some(Palette),
                None,
                Some(RestartLanguageServer),
                Some(DownloadDefinitions),
            ],
        ),
    ]
};

/// The registry entry of `command`.
pub fn entry(command: Command) -> &'static Entry {
    COMMANDS
        .iter()
        .find(|e| e.command == command)
        .expect("every command is in the registry")
}

/// One registry row: the command, its stable id (keymap files name it, so renaming one
/// breaks them), its palette title, and its default shortcuts (the first is shown).
pub struct Entry {
    pub command: Command,
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static [KeyboardShortcut],
}

const fn key(m: Modifiers, k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(m, k)
}
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const CMD_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;

/// Go back and Go forward (§7): Alt+Left and Alt+Right, as in VS Code on Windows and
/// Linux; Ctrl+- and Ctrl+Shift+- on macOS, where Option+Left moves by word.
#[cfg(not(target_os = "macos"))]
const BACK_KEYS: &[KeyboardShortcut] = &[key(Modifiers::ALT, Key::ArrowLeft)];
#[cfg(not(target_os = "macos"))]
const FORWARD_KEYS: &[KeyboardShortcut] = &[key(Modifiers::ALT, Key::ArrowRight)];
#[cfg(target_os = "macos")]
const BACK_KEYS: &[KeyboardShortcut] = &[key(Modifiers::CTRL, Key::Minus)];
#[cfg(target_os = "macos")]
const FORWARD_KEYS: &[KeyboardShortcut] =
    &[key(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::Minus)];

/// The registry (§7). Order is the palette's order for an empty query.
pub const COMMANDS: &[Entry] = &[
    Entry {
        command: Command::Palette,
        id: "command_palette",
        title: "Show all commands",
        keys: &[key(CMD_SHIFT, Key::P)],
    },
    Entry {
        command: Command::OpenFolder,
        id: "open_folder",
        title: "Open folder",
        keys: &[key(CMD, Key::O)],
    },
    Entry {
        command: Command::Save,
        id: "save",
        title: "Save",
        keys: &[key(CMD, Key::S)],
    },
    Entry {
        command: Command::SaveAll,
        id: "save_all",
        title: "Save all",
        keys: &[],
    },
    Entry {
        command: Command::CloseTab,
        id: "close_tab",
        title: "Close tab",
        keys: &[key(CMD, Key::W)],
    },
    Entry {
        command: Command::NextTab,
        id: "next_tab",
        title: "Next tab",
        keys: &[key(CMD, Key::PageDown)],
    },
    Entry {
        command: Command::RecentTab,
        id: "recent_tab",
        title: "Recently used tab",
        keys: &[key(CMD, Key::Tab)],
    },
    Entry {
        command: Command::RecentTabBack,
        id: "recent_tab_back",
        title: "Recently used tab, back",
        keys: &[key(CMD_SHIFT, Key::Tab)],
    },
    Entry {
        command: Command::PrevTab,
        id: "prev_tab",
        title: "Previous tab",
        keys: &[key(CMD, Key::PageUp)],
    },
    Entry {
        command: Command::Find,
        id: "find",
        title: "Find",
        keys: &[key(CMD, Key::F)],
    },
    Entry {
        command: Command::Replace,
        id: "replace",
        title: "Replace",
        keys: &[key(CMD, Key::H)],
    },
    Entry {
        command: Command::FindNext,
        id: "find_next",
        title: "Find next",
        keys: &[key(NONE, Key::F3)],
    },
    Entry {
        command: Command::FindPrev,
        id: "find_prev",
        title: "Find previous",
        keys: &[key(SHIFT, Key::F3)],
    },
    Entry {
        command: Command::ToggleSide,
        id: "toggle_side_panel",
        title: "Toggle side panel",
        keys: &[key(CMD, Key::B)],
    },
    Entry {
        command: Command::ToggleOutput,
        id: "toggle_output",
        title: "Toggle Output",
        keys: &[key(CMD, Key::J)],
    },
    Entry {
        command: Command::FocusTree,
        id: "focus_tree",
        title: "Focus the side panel tree",
        keys: &[key(CMD_SHIFT, Key::E)],
    },
    Entry {
        command: Command::ShowFiles,
        id: "show_files",
        title: "Show Files",
        keys: &[],
    },
    Entry {
        command: Command::ShowInstances,
        id: "show_instances",
        title: "Show Instances",
        keys: &[],
    },
    Entry {
        command: Command::FocusOutput,
        id: "focus_output",
        title: "Focus Output",
        keys: &[key(CMD_SHIFT, Key::U)],
    },
    Entry {
        command: Command::NextLocation,
        id: "next_location",
        title: "Go to next Output location",
        keys: &[key(NONE, Key::F8)],
    },
    Entry {
        command: Command::PrevLocation,
        id: "prev_location",
        title: "Go to previous Output location",
        keys: &[key(SHIFT, Key::F8)],
    },
    Entry {
        command: Command::TrustFolder,
        id: "trust_folder",
        title: "Trust this folder",
        keys: &[],
    },
    Entry {
        command: Command::OpenSettings,
        id: "open_settings",
        title: "Open settings",
        keys: &[key(CMD, Key::Comma)],
    },
    Entry {
        command: Command::OpenSettingsFile,
        id: "open_settings_file",
        title: "Open settings file",
        keys: &[],
    },
    Entry {
        command: Command::OpenWorkspaceSettings,
        id: "open_workspace_settings",
        title: "Open folder settings",
        keys: &[],
    },
    Entry {
        command: Command::OpenKeymap,
        id: "open_keymap",
        title: "Open keyboard shortcuts",
        keys: &[],
    },
    Entry {
        command: Command::HelpGettingStarted,
        id: "help_getting_started",
        title: "Help: Getting started",
        keys: &[],
    },
    Entry {
        command: Command::HelpUserGuide,
        id: "help_user_guide",
        title: "Help: User guide",
        keys: &[],
    },
    Entry {
        command: Command::InstallVsix,
        id: "install_vsix",
        title: "Install extension from VSIX…",
        keys: &[],
    },
    Entry {
        command: Command::ShowExtensions,
        id: "show_extensions",
        title: "Show extensions",
        keys: &[key(CMD_SHIFT, Key::X)],
    },
    Entry {
        command: Command::ShowSearch,
        id: "show_search",
        title: "Search in folder",
        keys: &[key(CMD_SHIFT, Key::F)],
    },
    Entry {
        command: Command::GoToFile,
        id: "go_to_file",
        title: "Go to file",
        keys: &[key(CMD, Key::P)],
    },
    Entry {
        command: Command::GoToLine,
        id: "go_to_line",
        title: "Go to line",
        keys: &[key(CMD, Key::G)],
    },
    Entry {
        command: Command::NavigateBack,
        id: "navigate_back",
        title: "Go back",
        keys: BACK_KEYS,
    },
    Entry {
        command: Command::NavigateForward,
        id: "navigate_forward",
        title: "Go forward",
        keys: FORWARD_KEYS,
    },
    Entry {
        command: Command::ToggleAgentPanel,
        id: "toggle_agent_panel",
        title: "Toggle agent panel",
        keys: &[key(CMD_ALT, Key::B)],
    },
    Entry {
        command: Command::ShowProblems,
        id: "show_problems",
        title: "Show Problems",
        keys: &[key(CMD_SHIFT, Key::M)],
    },
    Entry {
        command: Command::RestartLanguageServer,
        id: "restart_language_server",
        title: "Restart language server",
        keys: &[],
    },
    Entry {
        command: Command::DownloadDefinitions,
        id: "download_roblox_definitions",
        title: "Download Roblox type definitions",
        keys: &[],
    },
    Entry {
        command: Command::TriggerSuggest,
        id: "trigger_suggest",
        title: "Show completions",
        keys: &[key(CMD, Key::Space)],
    },
    Entry {
        command: Command::ShowHover,
        id: "show_hover",
        title: "Show hover",
        keys: &[],
    },
    Entry {
        command: Command::GoToDefinition,
        id: "go_to_definition",
        title: "Go to definition",
        keys: &[key(NONE, Key::F12)],
    },
    Entry {
        command: Command::FindReferences,
        id: "find_references",
        title: "Find all references",
        keys: &[key(SHIFT, Key::F12)],
    },
    Entry {
        command: Command::FormatDocument,
        id: "format_document",
        title: "Format document",
        keys: &[key(Modifiers::SHIFT.plus(Modifiers::ALT), Key::F)],
    },
    Entry {
        command: Command::GoToSymbol,
        id: "go_to_symbol",
        title: "Go to symbol in file",
        keys: &[key(CMD_SHIFT, Key::O)],
    },
    Entry {
        command: Command::GoToWorkspaceSymbol,
        id: "go_to_workspace_symbol",
        title: "Go to symbol in folder",
        keys: &[key(CMD, Key::T)],
    },
    Entry {
        command: Command::Rename,
        id: "rename",
        title: "Rename symbol",
        keys: &[key(NONE, Key::F2)],
    },
    Entry {
        command: Command::CodeActions,
        id: "code_actions",
        title: "Show code actions",
        keys: &[key(CMD, Key::Period)],
    },
    Entry {
        command: Command::ShowSourceControl,
        id: "show_source_control",
        title: "Show source control",
        keys: &[key(CMD_SHIFT, Key::G)],
    },
    Entry {
        command: Command::StageHunk,
        id: "stage_hunk",
        title: "Stage hunk",
        keys: &[],
    },
    Entry {
        command: Command::DiscardHunk,
        id: "discard_hunk",
        title: "Discard hunk",
        keys: &[],
    },
    Entry {
        command: Command::SwitchBranch,
        id: "switch_branch",
        title: "Switch branch",
        keys: &[],
    },
    Entry {
        command: Command::GitFetch,
        id: "git_fetch",
        title: "Git: Fetch",
        keys: &[],
    },
    Entry {
        command: Command::GitPull,
        id: "git_pull",
        title: "Git: Pull",
        keys: &[],
    },
    Entry {
        command: Command::GitPush,
        id: "git_push",
        title: "Git: Push",
        keys: &[],
    },
    Entry {
        command: Command::RunTask,
        id: "run_task",
        title: "Run task",
        keys: &[],
    },
    Entry {
        command: Command::RunBuildTask,
        id: "run_build_task",
        title: "Run build task",
        keys: &[key(CMD_SHIFT, Key::B)],
    },
    Entry {
        command: Command::Run,
        id: "run",
        title: "Run",
        keys: &[key(NONE, Key::F5)],
    },
    Entry {
        command: Command::TestAtCaret,
        id: "test_at_caret",
        title: "Test: Run the test at the caret",
        keys: &[key(NONE, Key::F6)],
    },
    Entry {
        command: Command::TestFile,
        id: "test_file",
        title: "Test: Run the tests in this file",
        keys: &[key(SHIFT, Key::F6)],
    },
    Entry {
        command: Command::TestAll,
        id: "test_all",
        title: "Test: Run all tests",
        keys: &[key(CMD_SHIFT, Key::F6)],
    },
    Entry {
        command: Command::DebugStart,
        id: "debug_start",
        title: "Debug: Start debugging",
        keys: &[key(CMD, Key::F5)],
    },
    Entry {
        command: Command::DebugStop,
        id: "debug_stop",
        title: "Debug: Stop",
        keys: &[key(SHIFT, Key::F5)],
    },
    Entry {
        command: Command::DebugStepOver,
        id: "debug_step_over",
        title: "Debug: Step over",
        keys: &[key(NONE, Key::F10)],
    },
    Entry {
        command: Command::DebugStepIn,
        id: "debug_step_in",
        title: "Debug: Step in",
        keys: &[key(NONE, Key::F11)],
    },
    Entry {
        command: Command::DebugStepOut,
        id: "debug_step_out",
        title: "Debug: Step out",
        keys: &[key(SHIFT, Key::F11)],
    },
    Entry {
        command: Command::ToggleBreakpoint,
        id: "toggle_breakpoint",
        title: "Debug: Toggle breakpoint",
        keys: &[key(NONE, Key::F9)],
    },
    Entry {
        command: Command::AgentSlash,
        id: "agent_slash_command",
        title: "Agent: Run a slash command",
        keys: &[],
    },
    Entry {
        command: Command::BlameLine,
        id: "blame_line",
        title: "Blame line",
        keys: &[],
    },
    Entry {
        command: Command::DiffHead,
        id: "diff_head",
        title: "Diff against HEAD",
        keys: &[],
    },
    Entry {
        command: Command::AcceptCurrent,
        id: "accept_current_change",
        title: "Accept current change",
        keys: &[],
    },
    Entry {
        command: Command::AcceptIncoming,
        id: "accept_incoming_change",
        title: "Accept incoming change",
        keys: &[],
    },
    Entry {
        command: Command::AcceptBoth,
        id: "accept_both_changes",
        title: "Accept both changes",
        keys: &[],
    },
    Entry {
        command: Command::NextConflict,
        id: "next_conflict",
        title: "Next conflict",
        keys: &[],
    },
    Entry {
        command: Command::PrevConflict,
        id: "previous_conflict",
        title: "Previous conflict",
        keys: &[],
    },
    Entry {
        command: Command::ShowTerminal,
        id: "show_terminal",
        title: "Show terminal",
        keys: &[key(CMD, Key::Backtick)],
    },
    Entry {
        command: Command::NewTerminal,
        id: "new_terminal",
        title: "New terminal",
        keys: &[key(CMD_SHIFT, Key::Backtick)],
    },
    Entry {
        command: Command::KillTerminal,
        id: "kill_terminal",
        title: "Kill terminal",
        keys: &[],
    },
    Entry {
        command: Command::FoldAll,
        id: "fold_all",
        title: "Fold all",
        keys: &[],
    },
    Entry {
        command: Command::UnfoldAll,
        id: "unfold_all",
        title: "Unfold all",
        keys: &[],
    },
    Entry {
        command: Command::Undo,
        id: "undo",
        title: "Undo",
        keys: &[],
    },
    Entry {
        command: Command::Redo,
        id: "redo",
        title: "Redo",
        keys: &[],
    },
    Entry {
        command: Command::Cut,
        id: "cut",
        title: "Cut",
        keys: &[],
    },
    Entry {
        command: Command::Copy,
        id: "copy",
        title: "Copy",
        keys: &[],
    },
    Entry {
        command: Command::Paste,
        id: "paste",
        title: "Paste",
        keys: &[],
    },
    Entry {
        command: Command::SelectAll,
        id: "select_all",
        title: "Select all",
        keys: &[],
    },
    Entry {
        command: Command::ToggleBlockComment,
        id: "toggle_block_comment",
        title: "Toggle block comment",
        keys: &[],
    },
    Entry {
        command: Command::NewFile,
        id: "new_file",
        title: "New file",
        keys: &[key(CMD, Key::N)],
    },
    Entry {
        command: Command::NewFolder,
        id: "new_folder",
        title: "New folder",
        keys: &[],
    },
    Entry {
        command: Command::OpenFile,
        id: "open_file",
        title: "Open file…",
        keys: &[],
    },
    Entry {
        command: Command::SaveAs,
        id: "save_as",
        title: "Save as…",
        keys: &[key(CMD_SHIFT, Key::S)],
    },
    Entry {
        command: Command::CloseOtherTabs,
        id: "close_other_tabs",
        title: "Close other tabs",
        keys: &[],
    },
    Entry {
        command: Command::CloseAllTabs,
        id: "close_all_tabs",
        title: "Close all tabs",
        keys: &[],
    },
    Entry {
        command: Command::RenameFile,
        id: "rename_file",
        title: "Rename file…",
        keys: &[],
    },
    Entry {
        command: Command::RevealInFiles,
        id: "reveal_in_files",
        title: "Reveal active file in Files",
        keys: &[],
    },
    Entry {
        command: Command::RevealInOs,
        id: "reveal_in_os",
        title: "Reveal active file in the file manager",
        keys: &[],
    },
    Entry {
        command: Command::CopyPath,
        id: "copy_path",
        title: "Copy path of active file",
        keys: &[],
    },
    Entry {
        command: Command::CopyRelativePath,
        id: "copy_relative_path",
        title: "Copy relative path of active file",
        keys: &[],
    },
    Entry {
        command: Command::Quit,
        id: "quit",
        title: "Exit",
        keys: &[],
    },
];

/// The code view's keys for its own editing commands. They are shown beside the commands
/// and not bound here: bound, they would take Ctrl+Z and Ctrl+C from every text field.
const EDITOR_KEYS: &[(Command, &[KeyboardShortcut])] = &[
    (Command::Undo, &[key(CMD, Key::Z)]),
    (Command::Redo, &[key(CMD, Key::Y)]),
    (Command::Cut, &[key(CMD, Key::X)]),
    (Command::Copy, &[key(CMD, Key::C)]),
    (Command::Paste, &[key(CMD, Key::V)]),
    (Command::SelectAll, &[key(CMD, Key::A)]),
    (
        Command::ToggleBlockComment,
        &[key(Modifiers::SHIFT.plus(Modifiers::ALT), Key::A)],
    ),
];

// ---------------------------------------------------------------------- keymap

/// Where a binding applies: anywhere, or only while that part of the window has keyboard
/// focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    Editor,
    Tree,
    Output,
    Find,
}

/// One shortcut (one key or a two-step chord) bound to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub keys: Vec<KeyboardShortcut>,
    pub command: Command,
    pub when: When,
}

/// The effective bindings: `keymap.toml` entries first, then the registry defaults it did
/// not remove. Dispatch tries the most modifiers first (egui's `consume_shortcut` ignores
/// extra Shift and Alt, so Ctrl+Shift+Tab must come before Ctrl+Tab), then focus-specific
/// bindings before `Always` ones, then file order.
pub struct Keymap {
    /// User entries, then defaults.
    bindings: Vec<Binding>,
    /// Indexes into `bindings` in dispatch order.
    order: Vec<usize>,
    /// The first step of a chord, waiting for the second key.
    pending: Option<KeyboardShortcut>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeymapFile {
    #[serde(default)]
    bind: Vec<toml::Spanned<BindEntry>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindEntry {
    key: Option<String>,
    command: String,
    when: Option<String>,
}

/// Parses `ctrl+shift+p` or a chord `ctrl+k ctrl+c`. `ctrl` and `cmd` both mean the
/// platform's command key (Ctrl, or ⌘ on macOS), as the defaults do. Key names are egui's
/// (`PageDown`, `F3`, `Escape`, `Comma` or `,`), any case.
pub fn parse_keys(s: &str) -> Result<Vec<KeyboardShortcut>, String> {
    let strokes: Vec<&str> = s.split_whitespace().collect();
    if strokes.is_empty() || strokes.len() > 2 {
        return Err(format!("\"{s}\": give one key or a two-step chord"));
    }
    strokes
        .iter()
        .map(|stroke| {
            let mut rest = *stroke;
            let mut m = Modifiers::NONE;
            loop {
                let lower = rest.to_ascii_lowercase();
                let (len, add) = if lower.starts_with("ctrl+") || lower.starts_with("cmd+") {
                    (lower.find('+').unwrap() + 1, Modifiers::COMMAND)
                } else if lower.starts_with("shift+") {
                    (6, Modifiers::SHIFT)
                } else if lower.starts_with("alt+") {
                    (4, Modifiers::ALT)
                } else {
                    break;
                };
                m = m.plus(add);
                rest = &rest[len..];
            }
            Key::ALL
                .iter()
                .copied()
                .find(|k| k.name().eq_ignore_ascii_case(rest))
                .or_else(|| Key::from_name(rest))
                .map(|k| KeyboardShortcut::new(m, k))
                .ok_or_else(|| format!("unknown key \"{rest}\" in \"{s}\""))
        })
        .collect()
}

/// A shortcut as `keymap.toml` writes it and [`parse_keys`] reads it: `ctrl+shift+p`.
pub fn keys_text(k: &KeyboardShortcut) -> String {
    let m = k.modifiers;
    let mut out = String::new();
    for (held, name) in [
        (m.command || m.ctrl || m.mac_cmd, "ctrl+"),
        (m.shift, "shift+"),
        (m.alt, "alt+"),
    ] {
        if held {
            out.push_str(name);
        }
    }
    out + &k.logical_key.name().to_lowercase()
}

/// `text`, a `keymap.toml`, with the command `id` bound to `keys` alone (ADR 0023): its
/// other entries are taken out, the ones that removed a default too. `None` only takes them
/// out, which gives the command its default keys back. Everything else in the file stays.
pub fn rebind(text: &str, id: &str, keys: Option<&KeyboardShortcut>) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        format!("the file has a mistake: {}", e.message().trim())
    })?;
    let Some(e) = COMMANDS.iter().find(|e| e.id == id) else {
        return Err(format!("unknown command \"{id}\""));
    };
    let binds = doc
        .entry("bind")
        .or_insert_with(|| toml_edit::Item::ArrayOfTables(Default::default()))
        .as_array_of_tables_mut()
        .ok_or("bind is not a list of [[bind]] entries")?;
    let removed = format!("-{id}");
    binds.retain(|b| {
        let command = b.get("command").and_then(|c| c.as_str());
        command != Some(id) && command != Some(removed.as_str())
    });
    let mut entry = |key: Option<String>, command: &str| {
        let mut t = toml_edit::Table::new();
        if let Some(k) = key {
            t.insert("key", toml_edit::value(k));
        }
        t.insert("command", toml_edit::value(command));
        binds.push(t);
    };
    // The new keys in place of the default ones; the default ones need no entry.
    if let Some(k) = keys.filter(|k| e.keys != [**k]) {
        if !e.keys.is_empty() {
            entry(None, &removed);
        }
        entry(Some(keys_text(k)), id);
    }
    if binds.is_empty() {
        doc.remove("bind");
    }
    Ok(doc.to_string())
}

fn parse_when(s: &str) -> Option<When> {
    Some(match s {
        "editor" => When::Editor,
        "tree" => When::Tree,
        "output" => When::Output,
        "find" => When::Find,
        _ => return None,
    })
}

fn weight(m: Modifiers) -> u8 {
    u8::from(m.command) + u8::from(m.ctrl) + u8::from(m.shift) + u8::from(m.alt)
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::from_toml("", Path::new(crate::settings::KEYMAP_FILE)).0
    }
}

impl Keymap {
    /// The keymap from a `keymap.toml`'s text. Bad entries are skipped and reported; a file
    /// that does not parse leaves the defaults alone.
    pub fn from_toml(text: &str, file: &Path) -> (Keymap, Vec<Problem>) {
        let mut problems = Vec::new();
        let entries = match toml::from_str::<KeymapFile>(text) {
            Ok(f) => f.bind,
            Err(e) => {
                problems.push(toml_problem(text, file, &e));
                Vec::new()
            }
        };
        let mut user = Vec::new();
        let mut removed: Vec<(Command, Option<Vec<KeyboardShortcut>>)> = Vec::new();
        for spanned in entries {
            let line = crate::settings::line_of(text, spanned.span().start);
            let mut problem = |message: String| {
                problems.push(Problem {
                    file: file.to_path_buf(),
                    line,
                    message,
                    error: true,
                })
            };
            let b = spanned.into_inner();
            let (remove, id) = match b.command.strip_prefix('-') {
                Some(id) => (true, id),
                None => (false, b.command.as_str()),
            };
            let Some(e) = COMMANDS.iter().find(|e| e.id == id) else {
                problem(format!("unknown command \"{id}\""));
                continue;
            };
            let keys = match b.key.as_deref().map(parse_keys) {
                Some(Ok(k)) => Some(k),
                Some(Err(m)) => {
                    problem(m);
                    continue;
                }
                None => None,
            };
            let when = match b.when.as_deref() {
                None => When::Always,
                Some(w) => match parse_when(w) {
                    Some(w) => w,
                    None => {
                        problem(format!(
                            "unknown when \"{w}\": use editor, tree, output or find"
                        ));
                        continue;
                    }
                },
            };
            if remove {
                removed.push((e.command, keys));
            } else if let Some(keys) = keys {
                user.push(Binding {
                    keys,
                    command: e.command,
                    when,
                });
            } else {
                problem(format!("[[bind]] for \"{id}\" needs a key"));
            }
        }
        let defaults = COMMANDS.iter().flat_map(|e| {
            e.keys.iter().map(|k| Binding {
                keys: vec![*k],
                command: e.command,
                when: When::Always,
            })
        });
        let mut bindings: Vec<Binding> = user;
        bindings.extend(defaults.filter(|d| {
            !removed
                .iter()
                .any(|(c, k)| *c == d.command && k.as_ref().is_none_or(|k| *k == d.keys))
        }));
        let mut order: Vec<usize> = (0..bindings.len()).collect();
        order.sort_by_key(|&i| {
            let b = &bindings[i];
            (
                std::cmp::Reverse(weight(b.keys[0].modifiers)),
                b.when == When::Always,
            )
        });
        (
            Keymap {
                bindings,
                order,
                pending: None,
            },
            problems,
        )
    }

    /// The shortcut the palette shows for `command`: a user binding, then a default, then
    /// the code view's own key.
    pub fn keys_for(&self, command: Command) -> Option<&[KeyboardShortcut]> {
        let own = || EDITOR_KEYS.iter().find(|(c, _)| *c == command);
        self.bindings
            .iter()
            .find(|b| b.command == command)
            .map(|b| b.keys.as_slice())
            .or_else(|| own().map(|(_, k)| *k))
    }

    /// Whether `keymap.toml` changed `command`'s keys: bound it, or took a default away.
    pub fn customised(&self, command: Command) -> bool {
        let now = self.bindings.iter().filter(|b| b.command == command);
        let now: Vec<&[KeyboardShortcut]> = now.map(|b| b.keys.as_slice()).collect();
        let default = entry(command).keys;
        now.len() != default.len() || now.iter().zip(default).any(|(n, d)| *n != [*d])
    }

    /// The other commands a press of `keys` would also mean, by title: bound to the same
    /// keys, whatever part of the window they are for.
    pub fn clashes(&self, command: Command, keys: &[KeyboardShortcut]) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = self
            .bindings
            .iter()
            .filter(|b| b.command != command && b.keys == keys)
            .map(|b| entry(b.command).title)
            .collect();
        out.dedup();
        out
    }

    fn in_order(&self) -> impl Iterator<Item = &Binding> {
        self.order.iter().map(|&i| &self.bindings[i])
    }

    /// The first step of a chord waiting for its second key, for the status bar.
    pub fn pending(&self) -> Option<KeyboardShortcut> {
        self.pending
    }

    /// Consumes this frame's key presses that match a binding for the focus context
    /// `now`, and returns the command to run. A chord's first step is held until the next
    /// key: a second step that matches no chord is swallowed and returned as `Err` with
    /// the chord's text, so the app can say so.
    pub fn dispatch(&mut self, ctx: &egui::Context, now: When) -> Result<Option<Command>, String> {
        let applies = |b: &Binding| b.when == When::Always || b.when == now;
        if let Some(first) = self.pending {
            let pressed = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Key { pressed: true, .. }))
            });
            if !pressed {
                return Ok(None);
            }
            self.pending = None;
            for b in self
                .in_order()
                .filter(|b| b.keys.len() == 2 && b.keys[0] == first)
            {
                if applies(b) && ctx.input_mut(|i| take(i, &b.keys[1])) {
                    return Ok(Some(b.command));
                }
            }
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)))
            });
            return Err(format!(
                "{} then that key is not a shortcut",
                ctx.format_shortcut(&first)
            ));
        }
        // A chord's first step wins over a single key bound to the same shortcut.
        let mut chord_start = None;
        for b in self.in_order().filter(|b| b.keys.len() == 2) {
            if applies(b) && ctx.input_mut(|i| take(i, &b.keys[0])) {
                chord_start = Some(b.keys[0]);
                break;
            }
        }
        if chord_start.is_some() {
            self.pending = chord_start;
            return Ok(None);
        }
        for b in self.in_order().filter(|b| b.keys.len() == 1) {
            if applies(b) && ctx.input_mut(|i| take(i, &b.keys[0])) {
                return Ok(Some(b.command));
            }
        }
        Ok(None)
    }
}

/// Consumes this frame's presses of `k`. egui's matching ignores an extra Shift or Alt;
/// arrow keys match their modifiers exactly, so Shift+Alt+Left is not Alt+Left (§7).
fn take(i: &mut egui::InputState, k: &KeyboardShortcut) -> bool {
    use Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    if !matches!(k.logical_key, ArrowLeft | ArrowRight | ArrowUp | ArrowDown) {
        return i.consume_shortcut(k);
    }
    let before = i.events.len();
    i.events.retain(|e| {
        !matches!(e, Event::Key { key, modifiers, pressed: true, .. }
            if *key == k.logical_key && modifiers.matches_exact(k.modifiers))
    });
    i.events.len() != before
}

/// `Ctrl+K Ctrl+C` for display.
pub fn format_keys(ctx: &egui::Context, keys: &[KeyboardShortcut]) -> String {
    keys.iter()
        .map(|k| ctx.format_shortcut(k))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Matches `query` as a case-insensitive subsequence of `text`. Returns a score (higher is
/// better) and the char positions matched, or `None` when some query char is missing.
/// Consecutive chars and word starts score higher; skipped chars after the first match cost.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let lower: Vec<char> = text.chars().map(fold).collect();
    let mut positions = Vec::new();
    fuzzy_chars(&fold_query(query), &lower, &mut positions).map(|s| (s, positions))
}

/// One char as fuzzy matching compares it: its first lowercase char.
pub fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// A query as [`fuzzy_chars`] takes it: folded, without whitespace.
pub fn fold_query(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(fold)
        .collect()
}

/// [`fuzzy`] over chars already folded, writing the matched positions into `positions`
/// (cleared first), so ranking many paths allocates nothing per path.
pub fn fuzzy_chars(query: &[char], text: &[char], positions: &mut Vec<usize>) -> Option<i32> {
    positions.clear();
    let mut score = 0;
    let mut at = 0;
    for &qc in query {
        let found = at + text.get(at..)?.iter().position(|&c| c == qc)?;
        score += 1;
        if let Some(&prev) = positions.last() {
            if found == prev + 1 {
                score += 5;
            } else {
                score -= (found - prev - 1).min(10) as i32;
            }
        }
        if found == 0 || !text[found - 1].is_alphanumeric() {
            score += 8;
        }
        positions.push(found);
        at = found + 1;
    }
    Some(score)
}

/// Which list the palette shows: commands (Ctrl+Shift+P, §4.20), files (Ctrl+P, §4.24), a
/// line number (Ctrl+G, §4.25), or the language server's symbols in the file (Ctrl+Shift+O)
/// or the folder (Ctrl+T, §4.28).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Commands,
    Files,
    Line,
    Symbols,
    WorkspaceSymbols,
    /// `Switch branch` (ADR 0014 decision 7).
    Branches,
    /// The shown agent thread's slash commands (M11).
    AgentCommands,
    /// The folder's tasks (M12).
    Tasks,
    /// A line of text a task asks for (ADR 0021 decision 4); the hint is what it asks.
    Input,
}

/// What the user picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Command(Command),
    /// A file, and the line from a `:line` suffix.
    File(PathBuf, Option<usize>),
    /// A 1-based line and column.
    Line(usize, usize),
    /// A symbol: its file and 1-based line and char column.
    Symbol(PathBuf, usize, usize),
    /// A branch to switch to, and whether to create it.
    Branch(String, bool),
    /// An agent slash command, by name.
    AgentCommand(String),
    /// A task to run, by name.
    Task(String),
    /// The text typed in the input mode; it may be empty.
    Input(String),
}

/// A symbol from the language server, for the symbol modes.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// Muted text after the name: the container, or the file for the folder mode.
    pub detail: String,
    /// The kind's icon and its colour.
    pub icon: crate::icons::Icon,
    pub colour: Color32,
    pub path: PathBuf,
    /// 1-based line and char column.
    pub line: usize,
    pub col: usize,
}

/// What the palette lists from, besides the registry.
pub struct Sources<'a> {
    pub keymap: &'a Keymap,
    pub index: Option<&'a FileIndex>,
    /// Recently opened files, newest first.
    pub recent: &'a [PathBuf],
    pub root: Option<&'a Path>,
    /// The active file's line count, for Go to line.
    pub lines: Option<usize>,
    /// The symbols for the symbol modes, and a number that changes when they do.
    pub symbols: &'a [Symbol],
    pub symbols_gen: u64,
    /// The local branches and the current one, for `Switch branch`.
    pub branches: &'a [String],
    pub branch: &'a str,
    /// The shown agent thread's slash commands: (name, description).
    pub agent_commands: &'a [(String, String)],
    /// The folder's tasks: (name, what it runs).
    pub tasks: &'a [(String, String)],
    /// What the input mode asks for.
    pub input: &'a str,
}

/// One palette row. Rows without a pick are notes (`Indexing…`).
#[derive(Clone)]
struct Row {
    glyph: Option<FileGlyph>,
    /// A symbol's kind icon and its colour.
    mark: Option<(crate::icons::Icon, Color32)>,
    title: String,
    /// Char positions in `title` that matched the query.
    bold: Vec<usize>,
    /// Muted text after the title (a file's folder).
    after: String,
    /// Right-aligned muted text (a command's shortcut).
    right: String,
    pick: Option<Pick>,
}

const MAX_ROWS: usize = 12;

/// `12` or `12:5` as (line, column); anything else is `None`.
pub fn parse_line(s: &str) -> Option<(usize, usize)> {
    let (l, c) = s.trim().split_once(':').unwrap_or((s.trim(), "1"));
    Some((l.parse().ok()?, c.parse().ok()?))
}

/// What a palette row list was made for: (mode, query, file index generation).
type RowsKey = (Mode, String, Option<u64>);

/// The palette's state: open or not, its mode, the typed query and the highlighted row.
#[derive(Default)]
pub struct Palette {
    pub open: bool,
    mode: Mode,
    query: String,
    selected: usize,
    focus: bool,
    /// Select the whole query on the next frame: text put there by [`Palette::show_text`].
    select_all: bool,
    /// The rows for a key: a big folder is ranked once per keystroke, not once per frame.
    cache: Option<(RowsKey, Vec<Row>)>,
}

impl Palette {
    pub fn show(&mut self, mode: Mode) {
        self.open = true;
        self.mode = mode;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
        self.cache = None;
    }

    /// [`Palette::show`] with `text` already typed, such as the last answer to a question.
    /// It is selected, so typing replaces it and Enter keeps it.
    pub fn show_text(&mut self, mode: Mode, text: &str) {
        self.show(mode);
        self.query = text.to_owned();
        self.select_all = true;
    }

    fn file_row(path: &Path, root: Option<&Path>, bold: &[usize], line: Option<usize>) -> Row {
        let rel = root.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
        let name = rel
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let dir = rel
            .parent()
            .map_or_else(String::new, |d| d.display().to_string());
        Row {
            glyph: Some(FileGlyph::for_path(path)),
            mark: None,
            title: name,
            bold: bold.to_vec(),
            after: dir,
            right: String::new(),
            pick: Some(Pick::File(path.to_path_buf(), line)),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    fn rows(&mut self, ctx: &egui::Context, src: &Sources<'_>) -> Vec<Row> {
        let generation = match self.mode {
            Mode::Symbols | Mode::WorkspaceSymbols => Some(src.symbols_gen),
            Mode::Branches => Some(src.branches.len() as u64),
            Mode::AgentCommands => Some(src.agent_commands.len() as u64),
            Mode::Tasks => Some(src.tasks.len() as u64),
            _ => src.index.map(|i| i.generation),
        };
        let key = (self.mode, self.query.clone(), generation);
        let building = src.index.and_then(FileIndex::building);
        if building.is_none()
            && let Some((k, rows)) = &self.cache
            && *k == key
        {
            return rows.clone();
        }
        let rows = match self.mode {
            Mode::Commands => {
                let mut found: Vec<(i32, usize, &Entry, Vec<usize>)> = COMMANDS
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.command != Command::Palette)
                    .filter_map(|(i, e)| fuzzy(&self.query, e.title).map(|(s, p)| (s, i, e, p)))
                    .collect();
                found.sort_by_key(|(s, i, _, _)| (std::cmp::Reverse(*s), *i));
                found
                    .into_iter()
                    .map(|(_, _, e, bold)| Row {
                        glyph: None,
                        mark: None,
                        title: e.title.to_owned(),
                        bold,
                        after: String::new(),
                        right: src
                            .keymap
                            .keys_for(e.command)
                            .map_or_else(String::new, |k| format_keys(ctx, k)),
                        pick: Some(Pick::Command(e.command)),
                    })
                    .collect()
            }
            Mode::Files => {
                let (q, line) = crate::index::line_suffix(&self.query);
                let mut rows = Vec::new();
                if let Some(n) = building {
                    rows.push(Row {
                        glyph: None,
                        mark: None,
                        title: format!("Indexing… {n} files"),
                        bold: Vec::new(),
                        after: String::new(),
                        right: String::new(),
                        pick: None,
                    });
                }
                if q.trim().is_empty() {
                    rows.extend(
                        src.recent
                            .iter()
                            .map(|p| Self::file_row(p, src.root, &[], line)),
                    );
                } else if let Some(index) = src.index {
                    let entries = index.entries();
                    rows.extend(crate::index::rank(entries, q, MAX_ROWS).into_iter().map(
                        |(i, pos)| {
                            let e = &entries[i];
                            let bold: Vec<usize> = pos
                                .into_iter()
                                .filter_map(|p| p.checked_sub(e.name_at))
                                .collect();
                            Self::file_row(&e.path, src.root, &bold, line)
                        },
                    ));
                }
                rows
            }
            Mode::Line => match (parse_line(&self.query), src.lines) {
                (None, Some(m)) if !self.query.trim().is_empty() => vec![Row {
                    glyph: None,
                    mark: None,
                    title: format!("Type a line number between 1 and {m}"),
                    bold: Vec::new(),
                    after: String::new(),
                    right: String::new(),
                    pick: None,
                }],
                _ => Vec::new(),
            },
            Mode::Input => Vec::new(),
            Mode::Tasks => {
                let q = self.query.trim();
                let mut found: Vec<(i32, usize, Vec<usize>)> = src
                    .tasks
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (n, _))| fuzzy(q, n).map(|(s, p)| (s, i, p)))
                    .collect();
                found.sort_by_key(|(s, i, _)| (std::cmp::Reverse(*s), *i));
                found
                    .into_iter()
                    .take(MAX_ROWS)
                    .map(|(_, i, bold)| {
                        let (name, what) = &src.tasks[i];
                        Row {
                            glyph: None,
                            mark: None,
                            title: name.clone(),
                            bold,
                            after: what.clone(),
                            right: String::new(),
                            pick: Some(Pick::Task(name.clone())),
                        }
                    })
                    .collect()
            }
            Mode::AgentCommands => {
                let q = self.query.trim().trim_start_matches('/');
                let mut found: Vec<(i32, usize, Vec<usize>)> = src
                    .agent_commands
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (n, _))| fuzzy(q, n).map(|(s, p)| (s, i, p)))
                    .collect();
                found.sort_by_key(|(s, i, _)| (std::cmp::Reverse(*s), *i));
                found
                    .into_iter()
                    .take(MAX_ROWS)
                    .map(|(_, i, bold)| {
                        let (name, desc) = &src.agent_commands[i];
                        Row {
                            glyph: None,
                            mark: None,
                            // The `/` before the name shifts the matched positions by one.
                            title: format!("/{name}"),
                            bold: bold.into_iter().map(|b| b + 1).collect(),
                            after: desc.clone(),
                            right: String::new(),
                            pick: Some(Pick::AgentCommand(name.clone())),
                        }
                    })
                    .collect()
            }
            Mode::Branches => {
                let q = self.query.trim();
                let mut rows: Vec<Row> = Vec::new();
                if !q.is_empty() && !src.branches.iter().any(|b| b == q) {
                    rows.push(Row {
                        glyph: None,
                        mark: None,
                        title: format!("Create branch {q}"),
                        bold: Vec::new(),
                        after: String::new(),
                        right: String::new(),
                        pick: Some(Pick::Branch(q.to_owned(), true)),
                    });
                }
                let mut found: Vec<(i32, usize, Vec<usize>)> = src
                    .branches
                    .iter()
                    .enumerate()
                    .filter_map(|(i, b)| fuzzy(q, b).map(|(s, p)| (s, i, p)))
                    .collect();
                found.sort_by_key(|(s, i, _)| (std::cmp::Reverse(*s), *i));
                rows.extend(found.into_iter().take(MAX_ROWS).map(|(_, i, bold)| {
                    let b = &src.branches[i];
                    Row {
                        glyph: None,
                        mark: None,
                        title: b.clone(),
                        bold,
                        after: String::new(),
                        right: if b == src.branch {
                            "current".to_owned()
                        } else {
                            String::new()
                        },
                        pick: Some(Pick::Branch(b.clone(), false)),
                    }
                }));
                rows
            }
            Mode::Symbols | Mode::WorkspaceSymbols => {
                let mut found: Vec<(i32, usize, Vec<usize>)> = src
                    .symbols
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| fuzzy(&self.query, &s.name).map(|(sc, p)| (sc, i, p)))
                    .collect();
                // An empty query keeps the server's order (the file's, for Ctrl+Shift+O).
                found.sort_by_key(|(sc, i, _)| (std::cmp::Reverse(*sc), *i));
                found
                    .into_iter()
                    .take(MAX_ROWS)
                    .map(|(_, i, bold)| {
                        let s = &src.symbols[i];
                        Row {
                            glyph: None,
                            mark: Some((s.icon, s.colour)),
                            title: s.name.clone(),
                            bold,
                            after: s.detail.clone(),
                            right: String::new(),
                            pick: Some(Pick::Symbol(s.path.clone(), s.line, s.col)),
                        }
                    })
                    .collect()
            }
        };
        self.cache = Some((key, rows.clone()));
        rows
    }

    /// Draws the palette while open, in its mode. Up/Down move, Enter or a click picks, Esc
    /// or a click outside closes. Returns what was picked.
    pub fn ui(&mut self, ctx: &egui::Context, src: &Sources<'_>) -> Option<Pick> {
        if !self.open {
            return None;
        }
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let rows = self.rows(ctx, src);
        let n = rows.len().min(MAX_ROWS);
        if n > 0 {
            if down {
                self.selected = (self.selected + 1) % n;
            }
            if up {
                self.selected = (self.selected + n - 1) % n;
            }
        }
        self.selected = self.selected.min(n.saturating_sub(1));
        let mut pick = match self.mode {
            Mode::Line => enter
                .then(|| parse_line(&self.query))
                .flatten()
                .map(|(l, c)| Pick::Line(l, c)),
            Mode::Input => enter.then(|| Pick::Input(self.query.clone())),
            _ if enter => rows.get(self.selected).and_then(|r| r.pick.clone()),
            _ => None,
        };
        let hint = match (self.mode, src.lines) {
            (Mode::Commands, _) => "Type a command".to_owned(),
            (Mode::Files, _) => "Go to file".to_owned(),
            (Mode::Line, Some(m)) => format!("Line number, 1 to {m}"),
            (Mode::Line, None) => "Line number".to_owned(),
            (Mode::Symbols, _) => "Go to symbol in file".to_owned(),
            (Mode::WorkspaceSymbols, _) => "Go to symbol in folder".to_owned(),
            (Mode::Branches, _) => "Switch to a branch, or type a new one".to_owned(),
            (Mode::AgentCommands, _) => "Run one of the agent's slash commands".to_owned(),
            (Mode::Tasks, _) => "Run a task".to_owned(),
            (Mode::Input, _) => src.input.to_owned(),
        };
        let empty = match self.mode {
            Mode::Commands => "No matching commands",
            Mode::Files if !self.query.trim().is_empty() => "No matching files",
            Mode::Symbols | Mode::WorkspaceSymbols if !self.query.trim().is_empty() => {
                "No matching symbols"
            }
            Mode::AgentCommands if src.agent_commands.is_empty() => {
                "The agent hasn't listed any commands yet"
            }
            Mode::Tasks if src.tasks.is_empty() => "No tasks: add them to .atomacode/tasks.toml",
            _ => "",
        };

        let id = Id::unique("command-palette");
        let frame = Frame::NONE
            .fill(theme::BG_SURFACE())
            .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
            .corner_radius(0)
            .inner_margin(Margin::same(8))
            .shadow(ctx.global_style().visuals.window_shadow);
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 64.0));
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(60))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                if std::mem::take(&mut self.select_all) {
                    // The field keeps its caret from the last use, which is a place in other text.
                    let field = id.with("query");
                    let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
                    let end = egui::text::CCursor::new(self.query.chars().count());
                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), field);
                }
                let edit = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(id.with("query"))
                        .hint_text(hint.as_str())
                        .font(theme::ui_font(theme::BODY))
                        .desired_width(f32::INFINITY),
                );
                crate::paint::name_input(&edit, &hint);
                if std::mem::take(&mut self.focus) || !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    self.selected = 0;
                }
                if rows.is_empty() && !empty.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(empty)
                            .font(theme::ui_font(theme::BODY))
                            .color(theme::TEXT_MUTED()),
                    );
                } else if !rows.is_empty() {
                    ui.add_space(6.0);
                }
                for (i, row) in rows.iter().take(MAX_ROWS).enumerate() {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    if resp.hovered() && ui.input(|inp| inp.pointer.delta() != egui::Vec2::ZERO) {
                        self.selected = i;
                    }
                    let p = ui.painter();
                    if i == self.selected && row.pick.is_some() {
                        p.rect_filled(rect, 0.0, theme::BG_PILL());
                    }
                    let mut x = rect.left() + 10.0;
                    if let Some(g) = row.glyph {
                        paint::file_glyph(p, pos2(x + 7.0, rect.center().y), g);
                        x += 22.0;
                    }
                    if let Some((icon, c)) = row.mark {
                        // The completion popup's kind icon (§4.28).
                        crate::icons::paint(p, pos2(x + 7.0, rect.center().y), icon, c);
                        x += 22.0;
                    }
                    let mut job = egui::text::LayoutJob::default();
                    let base = if row.pick.is_some() {
                        theme::TEXT_SECONDARY()
                    } else {
                        theme::TEXT_MUTED()
                    };
                    for (k, c) in row.title.chars().enumerate() {
                        let (font, colour) = if row.bold.contains(&k) {
                            (theme::semibold(theme::BODY), theme::TEXT_PRIMARY())
                        } else {
                            (theme::ui_font(theme::BODY), base)
                        };
                        job.append(
                            &c.to_string(),
                            0.0,
                            egui::text::TextFormat::simple(font, colour),
                        );
                    }
                    if !row.after.is_empty() {
                        job.append(
                            &row.after,
                            8.0,
                            egui::text::TextFormat::simple(
                                theme::ui_font(theme::SMALL),
                                theme::TEXT_MUTED(),
                            ),
                        );
                    }
                    job.wrap =
                        egui::text::TextWrapping::truncate_at_width(rect.right() - 120.0 - x);
                    let g = p.layout_job(job);
                    p.galley(
                        pos2(x, rect.center().y - g.size().y / 2.0),
                        g,
                        theme::TEXT_PRIMARY(),
                    );
                    if !row.right.is_empty() {
                        p.text(
                            pos2(rect.right() - 10.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            &row.right,
                            theme::ui_font(theme::SMALL),
                            theme::TEXT_MUTED(),
                        );
                    }
                    if resp.clicked() && row.pick.is_some() {
                        pick = row.pick.clone();
                    }
                }
            });
        if pick.is_some() || esc || modal.should_close() {
            self.open = false;
        }
        if src.index.and_then(FileIndex::building).is_some() && self.mode == Mode::Files {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        pick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_word_starts_and_runs() {
        assert!(fuzzy("tgo", "Toggle Output").is_some());
        assert!(fuzzy("xyz", "Toggle Output").is_none());
        assert_eq!(fuzzy("", "Save").map(|(s, _)| s), Some(0));
        let (_, pos) = fuzzy("to", "Toggle Output").unwrap();
        assert_eq!(pos, [0, 1]);
        // A word-start match beats a scattered one.
        let save = fuzzy("sa", "Save all").unwrap().0;
        let side = fuzzy("sa", "Show all commands").unwrap().0;
        assert!(save > side, "{save} vs {side}");
    }

    #[test]
    fn registry_ids_and_default_keys_are_unique_and_ordered() {
        for (i, a) in COMMANDS.iter().enumerate() {
            for b in &COMMANDS[i + 1..] {
                assert!(a.id != b.id, "duplicate id {}", a.id);
            }
        }
        let k = Keymap::default();
        let all: Vec<&Binding> = k.in_order().collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a.keys != b.keys, "duplicate shortcut {:?}", a.keys);
            }
        }
        let pos = |s: KeyboardShortcut| all.iter().position(|b| b.keys == [s]).unwrap();
        assert!(pos(key(CMD_SHIFT, Key::Tab)) < pos(key(CMD, Key::Tab)));
        assert!(pos(key(SHIFT, Key::F3)) < pos(key(NONE, Key::F3)));
        assert!(pos(key(SHIFT, Key::F8)) < pos(key(NONE, Key::F8)));
        assert!(
            pos(key(CMD_SHIFT, Key::S)) < pos(key(CMD, Key::S)),
            "Save as before Save"
        );
    }

    /// Go back and Go forward (§7): Alt+Left and Alt+Right on Windows and Linux, matched
    /// exactly, so Shift+Alt+Left and Ctrl+Alt+Left are not Go back; first in the Go menu.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn alt_arrows_go_back_and_forward_exactly() {
        let ctx = egui::Context::default();
        let mut k = Keymap::default();
        let alt = Modifiers::ALT;
        for (m, key, want) in [
            (alt, Key::ArrowLeft, Some(Command::NavigateBack)),
            (alt, Key::ArrowRight, Some(Command::NavigateForward)),
            (alt.plus(Modifiers::SHIFT), Key::ArrowLeft, None),
            (alt.plus(Modifiers::SHIFT), Key::ArrowRight, None),
            (alt.plus(Modifiers::COMMAND), Key::ArrowLeft, None),
            (Modifiers::COMMAND, Key::ArrowLeft, None),
        ] {
            let got = dispatch(&ctx, &mut k, When::Editor, vec![press(key, m)]);
            assert_eq!(got, Ok(want), "{m:?} {key:?}");
        }
        let (_, go) = MENUS.iter().find(|(t, _)| *t == "Go").unwrap();
        assert_eq!(
            go[..2],
            [Some(Command::NavigateBack), Some(Command::NavigateForward)]
        );
    }

    #[test]
    fn menus_name_registry_commands() {
        for (title, items) in MENUS {
            assert!(!items.is_empty(), "{title}");
            for c in items.iter().flatten() {
                assert!(!entry(*c).title.is_empty());
            }
        }
    }

    /// The help pages (user study item help-01): first in the Help menu, before the
    /// keyboard shortcuts, by their ids in the registry, and found in the palette.
    #[test]
    fn the_help_pages_are_in_the_help_menu_and_the_palette() {
        let (_, help) = MENUS
            .iter()
            .find(|(t, _)| *t == "Help")
            .expect("a Help menu");
        assert_eq!(
            help[..3],
            [
                Some(Command::HelpGettingStarted),
                Some(Command::HelpUserGuide),
                Some(Command::OpenKeymap)
            ]
        );
        for (id, c) in [
            ("help_getting_started", Command::HelpGettingStarted),
            ("help_user_guide", Command::HelpUserGuide),
        ] {
            let found = COMMANDS.iter().find(|e| e.id == id).map(|e| e.command);
            assert_eq!(found, Some(c));
        }
        assert!(fuzzy("getting started", entry(Command::HelpGettingStarted).title).is_some());
        assert!(fuzzy("guide", entry(Command::HelpUserGuide).title).is_some());
        assert!(fuzzy("help", entry(Command::HelpUserGuide).title).is_some());
    }

    #[test]
    fn parses_keys_and_chords() {
        assert_eq!(parse_keys("ctrl+shift+p"), Ok(vec![key(CMD_SHIFT, Key::P)]));
        assert_eq!(parse_keys("Shift+F3"), Ok(vec![key(SHIFT, Key::F3)]));
        assert_eq!(
            parse_keys("cmd+pagedown"),
            Ok(vec![key(CMD, Key::PageDown)])
        );
        assert_eq!(parse_keys("ctrl++"), Ok(vec![key(CMD, Key::Plus)]));
        assert_eq!(
            parse_keys("ctrl+k  ctrl+c"),
            Ok(vec![key(CMD, Key::K), key(CMD, Key::C)])
        );
        assert_eq!(
            parse_keys("alt+,"),
            Ok(vec![key(Modifiers::ALT, Key::Comma)])
        );
        assert!(parse_keys("ctrl+nope").is_err());
        assert!(parse_keys("").is_err());
        assert!(parse_keys("a b c").is_err());
    }

    #[test]
    fn keymap_file_adds_overrides_removes_and_reports() {
        let text = "\
[[bind]]
key = \"ctrl+shift+k\"
command = \"close_tab\"
when = \"editor\"

[[bind]]
command = \"-save\"

[[bind]]
key = \"ctrl+w\"
command = \"-close_tab\"

[[bind]]
key = \"ctrl+q\"
command = \"no_such\"

[[bind]]
key = \"ctrl+q\"
command = \"save\"
when = \"sidebar\"
";
        let (k, p) = Keymap::from_toml(text, Path::new("keymap.toml"));
        let lines: Vec<usize> = p.iter().map(|p| p.line).collect();
        assert_eq!(lines, [13, 17], "each entry's [[bind]] line: {p:?}");
        assert_eq!(
            k.keys_for(Command::CloseTab),
            Some(&[key(CMD_SHIFT, Key::K)][..])
        );
        assert!(
            k.keys_for(Command::Save).is_none(),
            "every save binding removed"
        );
        assert!(
            !k.bindings.iter().any(|b| b.keys == [key(CMD, Key::W)]),
            "only that one default removed"
        );
        let (k, p) = Keymap::from_toml("[[bind]\n", Path::new("keymap.toml"));
        assert_eq!(p.len(), 1);
        assert!(
            k.keys_for(Command::Save).is_some(),
            "a broken file keeps the defaults"
        );
    }

    /// The Settings window's Keyboard page (ADR 0023): a shortcut's text is what the file
    /// reads back, and one command's keys are rewritten with the rest of the file kept.
    #[test]
    fn a_command_is_rebound_in_the_keymap_file() {
        for k in [
            key(CMD_SHIFT, Key::P),
            key(SHIFT, Key::F3),
            key(CMD_ALT, Key::Comma),
            key(NONE, Key::F9),
            key(CMD, Key::Plus),
        ] {
            assert_eq!(parse_keys(&keys_text(&k)), Ok(vec![k]), "{}", keys_text(&k));
        }
        assert_eq!(keys_text(&key(CMD_SHIFT, Key::P)), "ctrl+shift+p");

        let file = Path::new("keymap.toml");
        let read = |text: &str| {
            let (k, problems) = Keymap::from_toml(text, file);
            assert!(problems.is_empty(), "{problems:?}\n{text}");
            k
        };
        let mine = "# my keys\n[[bind]]\nkey = \"ctrl+shift+k\"\ncommand = \"close_tab\"\n";
        // New keys take the place of the default ones, and the other entries stay.
        let new = key(CMD_ALT, Key::S);
        let text = rebind(mine, "save", Some(&new)).unwrap();
        assert!(text.starts_with(mine), "{text}");
        let k = read(&text);
        assert_eq!(k.keys_for(Command::Save), Some(&[new][..]));
        assert!(!k.bindings.iter().any(|b| b.keys == [key(CMD, Key::S)]));
        assert!(k.customised(Command::Save) && k.customised(Command::CloseTab));
        assert!(!k.customised(Command::SaveAll));
        // Binding it again leaves one entry for it; a command with no default needs no removal.
        let text = rebind(&text, "save", Some(&key(CMD_ALT, Key::D))).unwrap();
        assert_eq!(text.matches("\"save\"").count(), 1, "{text}");
        assert_eq!(text.matches("\"-save\"").count(), 1, "{text}");
        let text = rebind(&text, "trust_folder", Some(&key(CMD_ALT, Key::T))).unwrap();
        assert!(!text.contains("-trust_folder"), "{text}");
        assert_eq!(
            read(&text).keys_for(Command::TrustFolder),
            Some(&[key(CMD_ALT, Key::T)][..])
        );
        // The same keys on two commands are named.
        let both = rebind(&text, "save_all", Some(&key(CMD_ALT, Key::D))).unwrap();
        let k = read(&both);
        assert_eq!(
            k.clashes(Command::Save, &[key(CMD_ALT, Key::D)]),
            ["Save all"]
        );
        assert!(k.clashes(Command::Save, &[key(CMD, Key::S)]).is_empty());
        // Reset: its entries go, the default is back, and the user's other entry stays.
        let text = rebind(&text, "save", None).unwrap();
        let text = rebind(&text, "trust_folder", None).unwrap();
        assert_eq!(text, mine);
        assert!(!read(&text).customised(Command::Save));
        // The default keys again need no entry at all; an emptied file has no `bind` left.
        let text = rebind("", "save", Some(&key(CMD, Key::S))).unwrap();
        assert_eq!(text, "");
        assert!(rebind("", "no_such", None).is_err());
        assert!(rebind("[[bind]\n", "save", None).is_err());
    }

    fn press(k: Key, m: Modifiers) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }
    }

    /// Runs one frame of dispatch with these events.
    fn dispatch(
        ctx: &egui::Context,
        k: &mut Keymap,
        now: When,
        events: Vec<egui::Event>,
    ) -> Result<Option<Command>, String> {
        let mut r = Ok(None);
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| r = k.dispatch(ui.ctx(), now));
        out.textures_delta.clear();
        r
    }

    #[test]
    fn dispatch_honours_when_and_chords() {
        let ctx = egui::Context::default();
        let text = "\
[[bind]]
key = \"ctrl+k ctrl+w\"
command = \"save_all\"

[[bind]]
key = \"f2\"
command = \"find\"
when = \"editor\"
";
        let (mut k, p) = Keymap::from_toml(text, Path::new("keymap.toml"));
        assert!(p.is_empty(), "{p:?}");
        let ctrl = Modifiers::COMMAND;
        let shift_ctrl = ctrl.plus(Modifiers::SHIFT);
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Always,
                vec![press(Key::Tab, shift_ctrl)]
            ),
            Ok(Some(Command::RecentTabBack)),
            "Ctrl+Shift+Tab is not taken for Ctrl+Tab"
        );
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Tree,
                vec![press(Key::F2, Modifiers::NONE)]
            ),
            Ok(Some(Command::Rename)),
            "the editor-only binding doesn't fire in the tree; the default does"
        );
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Editor,
                vec![press(Key::F2, Modifiers::NONE)]
            ),
            Ok(Some(Command::Find))
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::K, ctrl)]),
            Ok(None)
        );
        assert!(k.pending().is_some());
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![]),
            Ok(None),
            "still waiting"
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::W, ctrl)]),
            Ok(Some(Command::SaveAll)),
            "the chord, not Ctrl+W"
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::K, ctrl)]),
            Ok(None)
        );
        assert!(
            dispatch(
                &ctx,
                &mut k,
                When::Always,
                vec![press(Key::X, Modifiers::NONE)]
            )
            .is_err()
        );
        assert!(k.pending().is_none());
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::W, ctrl)]),
            Ok(Some(Command::CloseTab)),
            "Ctrl+W alone still closes"
        );
    }

    #[test]
    fn palette_filters_and_runs_with_keys() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut p = Palette::default();
        p.show(Mode::Commands);
        let keymap = Keymap::default();
        let root = Path::new("/p");
        let recent = [root.join("src/init.luau")];
        let sym = |name: &str, line| Symbol {
            name: name.into(),
            detail: "Util".into(),
            icon: crate::icons::Icon::Function,
            colour: theme::SYN_FUNCTION(),
            path: root.join("src/Util.luau"),
            line,
            col: 10,
        };
        let symbols = [sym("add", 2), sym("greeting", 5), sym("addAll", 9)];
        let branches = ["main".to_owned(), "feature/x".to_owned()];
        let src = Sources {
            keymap: &keymap,
            index: None,
            recent: &recent,
            root: Some(root),
            lines: Some(40),
            symbols: &symbols,
            symbols_gen: 1,
            branches: &branches,
            branch: "main",
            agent_commands: &[],
            tasks: &[],
            input: "Port",
        };
        let frame = |p: &mut Palette, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut ran = None;
            let mut out = ctx.run_ui(input, |ui| ran = p.ui(ui.ctx(), &src));
            out.textures_delta.clear();
            ran
        };
        let key_ev = |k: Key| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let text = |s: &str| egui::Event::Text(s.into());
        frame(&mut p, vec![]);
        frame(&mut p, vec![text("tog out")]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Command(Command::ToggleOutput))
        );
        assert!(!p.open);
        p.show(Mode::Commands);
        frame(&mut p, vec![]);
        frame(&mut p, vec![key_ev(Key::Escape)]);
        assert!(!p.open, "Esc closes");
        // Go to file with an empty query lists recent files; `:line` carries through.
        p.show(Mode::Files);
        frame(&mut p, vec![text(":7")]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::File(recent[0].clone(), Some(7)))
        );
        // Go to line.
        p.show(Mode::Line);
        frame(&mut p, vec![text("12:3")]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Line(12, 3))
        );
        p.show(Mode::Line);
        frame(&mut p, vec![text("x")]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            None,
            "not a number"
        );
        assert!(p.open);
        assert_eq!(parse_line(" 5 "), Some((5, 1)));
        // A task's question: the text as typed, with the last answer already there.
        p.show_text(Mode::Input, "8080");
        frame(&mut p, vec![]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Input("8080".into())),
            "Enter keeps the last answer"
        );
        p.show_text(Mode::Input, "8080");
        frame(&mut p, vec![text("90")]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Input("90".into())),
            "typing replaces it"
        );
        assert!(!p.open);
        p.show(Mode::Input);
        frame(&mut p, vec![]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Input(String::new())),
            "an empty answer is an answer"
        );
        // Symbols: an empty query keeps the server's order; typing filters.
        p.show(Mode::Symbols);
        frame(&mut p, vec![]);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Symbol(root.join("src/Util.luau"), 2, 10))
        );
        p.show(Mode::WorkspaceSymbols);
        frame(&mut p, vec![text("gre")]);
        assert_eq!(p.query(), "gre");
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Pick::Symbol(root.join("src/Util.luau"), 5, 10))
        );
    }
}
