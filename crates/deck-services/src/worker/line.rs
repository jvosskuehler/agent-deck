//! Claude-Code-Mod „arbeiter-zeile“: Arbeiter und Subagents eines Chats unter der Eingabe.
//! `wt_agent.ps1` und auf dem Server `deck-server run` nennen den Ordner in
//! `CLAUDE_CODE_PLUGIN_DIRS`.

pub use deck_core::worker::LINE_MOD as MOD_DIR;

pub const MOD_FILES: [(&str, &str); 5] = [
    ("types/index.d.ts", include_str!("../../../../resources/mod/arbeiter-zeile/types/index.d.ts")),
    ("hooks/lines.ts", include_str!("../../../../resources/mod/arbeiter-zeile/hooks/lines.ts")),
    ("hooks/register.tsx", include_str!("../../../../resources/mod/arbeiter-zeile/hooks/register.tsx")),
    ("hooks/hooks.json", include_str!("../../../../resources/mod/arbeiter-zeile/hooks/hooks.json")),
    // Zuletzt: erst mit dem Manifest gilt der Ordner als Mod.
    (".claude-plugin/plugin.json", include_str!("../../../../resources/mod/arbeiter-zeile/.claude-plugin/plugin.json")),
];
