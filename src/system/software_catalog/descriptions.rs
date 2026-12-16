//! One line about each piece of software Omarchy's menu offers, keyed by
//! the menu id of the row that installs it (or removes it, for what the
//! menu only removes). The menu itself says what a thing is called, not
//! what it does; this table fills that in. An id it does not know shows no
//! description: a line is never made up from a name.

/// `(menu id, description)`: at most 60 characters, sentence case, no
/// trailing period.
const DESCRIPTIONS: &[(&str, &str)] = &[
    // Browsers
    (
        "install.browser.chromium",
        "Open-source browser that Chrome is built on",
    ),
    ("install.browser.chrome", "Google's web browser"),
    (
        "install.browser.edge",
        "Microsoft's Chromium-based web browser",
    ),
    (
        "install.browser.brave",
        "Privacy-focused browser that blocks ads and trackers",
    ),
    (
        "install.browser.brave-origin",
        "Minimal browser from the makers of Brave",
    ),
    (
        "install.browser.firefox",
        "Mozilla's open-source web browser",
    ),
    (
        "install.browser.zen",
        "Privacy-focused browser built on Firefox",
    ),
    (
        "install.browser.ladybird",
        "Independent web browser with its own engine, in alpha",
    ),
    // Editors
    (
        "install.editor.vscode",
        "Microsoft's extensible code editor",
    ),
    (
        "install.editor.cursor",
        "AI code editor, formerly called Cursor",
    ),
    (
        "install.editor.zed",
        "Fast, collaborative code editor written in Rust",
    ),
    (
        "install.editor.sublime",
        "Fast, lightweight text and code editor",
    ),
    (
        "install.editor.helix",
        "Modal terminal editor with built-in language support",
    ),
    ("install.editor.vim", "The classic modal text editor"),
    (
        "install.editor.emacs",
        "Extensible, self-documenting text editor",
    ),
    // Terminals
    (
        "install.terminal.alacritty",
        "Fast, GPU-accelerated terminal emulator",
    ),
    (
        "install.terminal.foot",
        "Fast, lightweight Wayland terminal emulator",
    ),
    (
        "install.terminal.ghostty",
        "Fast, native, feature-rich terminal emulator",
    ),
    (
        "install.terminal.kitty",
        "GPU-based terminal emulator with tabs and splits",
    ),
    // AI desktop apps
    (
        "install.ai.desktop.amp",
        "Amp coding agent as a desktop app",
    ),
    (
        "install.ai.desktop.antigravity",
        "Google's agent-first coding app",
    ),
    (
        "install.ai.desktop.chatgpt",
        "OpenAI's ChatGPT as a desktop app",
    ),
    (
        "install.ai.desktop.claude",
        "Anthropic's Claude as a desktop app",
    ),
    ("install.ai.desktop.grok-bot", "Grok desktop agent from xAI"),
    (
        "install.ai.desktop.herdr",
        "Workspace manager for AI coding agents",
    ),
    (
        "install.ai.desktop.hermes",
        "Desktop app for the Hermes agent",
    ),
    (
        "install.ai.desktop.lm-studio",
        "Download and run language models locally",
    ),
    (
        "install.ai.desktop.openclaw",
        "AI agent platform with a web control panel",
    ),
    (
        "install.ai.desktop.opencode",
        "Open-source AI coding agent as a desktop app",
    ),
    (
        "install.ai.desktop.perplexity",
        "Perplexity's AI search as a desktop app",
    ),
    (
        "install.ai.desktop.t3-code",
        "Desktop app for AI coding agents",
    ),
    // AI coding CLIs
    (
        "install.ai.cli.claude",
        "Anthropic's coding agent for the terminal",
    ),
    (
        "install.ai.cli.codex",
        "OpenAI's coding agent for the terminal",
    ),
    (
        "install.ai.cli.opencode",
        "Open-source AI coding agent for the terminal",
    ),
    ("install.ai.cli.amp", "Amp coding agent in the terminal"),
    (
        "install.ai.cli.antigravity",
        "Google's Antigravity coding agent for the terminal",
    ),
    (
        "install.ai.cli.copilot",
        "GitHub's coding agent for the terminal",
    ),
    (
        "install.ai.cli.crush",
        "Charm's coding agent for the terminal",
    ),
    (
        "install.ai.cli.cursor",
        "Cursor's coding agent for the terminal",
    ),
    (
        "install.ai.cli.deepseek",
        "DeepSeek's coding agent for the terminal",
    ),
    (
        "install.ai.cli.devin",
        "Cognition's Devin coding agent for the terminal",
    ),
    (
        "install.ai.cli.freebuff",
        "Free AI coding agent for the terminal",
    ),
    (
        "install.ai.cli.grok",
        "Coding agent from xAI for the terminal",
    ),
    (
        "install.ai.cli.kilo",
        "Open-source coding agent for the terminal",
    ),
    (
        "install.ai.cli.kimi",
        "Moonshot AI's coding agent for the terminal",
    ),
    (
        "install.ai.cli.minimax",
        "MiniMax's coding agent for the terminal",
    ),
    (
        "install.ai.cli.muse",
        "Meta's coding agent for the terminal",
    ),
    (
        "install.ai.cli.oh-my-pi",
        "Terminal coding agent with the editor wired in",
    ),
    (
        "install.ai.cli.ori",
        "OpenRouter's local agent for the terminal",
    ),
    (
        "install.ai.cli.qwen",
        "Open-source coding agent tuned for Qwen models",
    ),
    (
        "install.ai.cli.ollama",
        "Run open language models on this machine",
    ),
    // CLI tools
    (
        "install.cli.basecamp",
        "Basecamp project management from the terminal",
    ),
    (
        "install.cli.cloudflare",
        "Manage Cloudflare from the terminal",
    ),
    ("install.cli.github", "GitHub's command-line tool, gh"),
    ("install.cli.hey", "HEY email from the terminal"),
    (
        "install.cli.hunk",
        "Terminal diff viewer for reviewing changes",
    ),
    // Services
    (
        "install.service.1password",
        "Password manager and secure wallet",
    ),
    ("install.service.bitwarden", "Open-source password manager"),
    ("install.service.dropbox", "Cloud file storage and sync"),
    (
        "install.service.dingtalk",
        "Alibaba's workplace chat and meetings",
    ),
    (
        "install.service.microsoft",
        "Outlook, Word, Excel, PowerPoint, Teams, OneDrive",
    ),
    ("install.service.nordvpn", "NordVPN's VPN client"),
    (
        "install.service.notion",
        "Notes, docs and wikis in one workspace",
    ),
    (
        "install.service.once",
        "Install and run self-hosted web apps",
    ),
    (
        "install.service.signal",
        "Private, end-to-end encrypted messenger",
    ),
    ("install.service.slack", "Team chat and collaboration"),
    (
        "install.service.tailscale",
        "Mesh VPN that connects your devices",
    ),
    ("install.service.wechat", "Tencent's messaging app"),
    (
        "remove.service.ssh-agent",
        "GNOME's SSH agent, which holds your SSH keys",
    ),
    // Gaming
    ("install.gaming.steam", "Valve's game store and launcher"),
    ("install.gaming.epic", "The Epic Games Store launcher"),
    (
        "install.gaming.retroarch",
        "Front end for emulators and game engines",
    ),
    (
        "install.gaming.minecraft",
        "The official Minecraft launcher",
    ),
    (
        "install.gaming.vibes",
        "Add a browser game to Game Vibes from git",
    ),
    (
        "install.gaming.geforce-now",
        "NVIDIA's cloud gaming service",
    ),
    (
        "install.gaming.xbox-cloud",
        "Microsoft's cloud gaming, as a web app",
    ),
    (
        "install.gaming.xbox-controllers",
        "Support for Xbox wireless controllers",
    ),
    (
        "install.gaming.moonlight",
        "Stream games from your own gaming PC",
    ),
    (
        "install.gaming.battlenet",
        "Blizzard's game launcher, run through Proton",
    ),
    ("install.gaming.lutris", "Open gaming platform for Linux"),
    (
        "install.gaming.heroic",
        "Launcher for Epic, GOG and Amazon games",
    ),
    (
        "install.gaming.retro-launcher",
        "Make a launcher for a RetroArch game",
    ),
    ("install.gaming.tools", "MangoHud, Gamescope and GameMode"),
    // Development
    (
        "install.development.rails",
        "Ruby and the Rails web framework",
    ),
    (
        "install.development.docker-dbs",
        "Run a database in a Docker container",
    ),
    (
        "install.development.go",
        "Google's compiled, concurrent language",
    ),
    (
        "install.development.python",
        "General-purpose scripting language",
    ),
    (
        "install.development.zig",
        "Low-level language and C toolchain",
    ),
    (
        "install.development.rust",
        "Memory-safe systems language with Cargo",
    ),
    ("install.development.java", "The Java development kit"),
    (
        "install.development.dotnet",
        "Microsoft's .NET SDK for C# and F#",
    ),
    (
        "install.development.ocaml",
        "Functional language with a strong type system",
    ),
    (
        "install.development.clojure",
        "Lisp for the Java virtual machine",
    ),
    (
        "install.development.scala",
        "Functional and object-oriented JVM language",
    ),
    (
        "install.development.javascript.node",
        "JavaScript runtime built on V8",
    ),
    (
        "install.development.javascript.bun",
        "Fast JavaScript runtime, bundler and test runner",
    ),
    (
        "install.development.javascript.deno",
        "Secure runtime for JavaScript and TypeScript",
    ),
    (
        "install.development.php.php",
        "The PHP language and Composer",
    ),
    ("install.development.php.laravel", "PHP web framework"),
    (
        "install.development.php.symfony",
        "PHP web framework and components",
    ),
    (
        "install.development.elixir.elixir",
        "Functional language on the Erlang VM",
    ),
    ("install.development.elixir.phoenix", "Elixir web framework"),
    // Dictation (the menu only removes these)
    (
        "remove.dictation.hex",
        "Voice dictation: hold a key, speak, it types",
    ),
    (
        "remove.dictation.superwhisper",
        "Local and cloud voice dictation",
    ),
    ("remove.dictation.voxtype", "Push-to-talk voice to text"),
];

/// The description of a menu row, if this table has one.
pub fn of(key: &str) -> Option<&'static str> {
    DESCRIPTIONS
        .iter()
        .find_map(|(id, text)| (*id == key).then_some(*text))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::DESCRIPTIONS;

    #[test]
    fn descriptions_are_short_lines() {
        let mut seen = HashSet::new();
        for (id, text) in DESCRIPTIONS {
            assert!(seen.insert(id), "{id} is described twice");
            assert!(
                id.starts_with("install.") || id.starts_with("remove."),
                "{id} is not a menu id"
            );
            assert!(text.chars().count() <= 60, "{id}: longer than 60");
            assert!(!text.ends_with('.'), "{id}: ends with a period");
            assert!(
                text.chars().next().is_some_and(|c| !c.is_lowercase()),
                "{id}: starts in lower case"
            );
        }
    }
}
