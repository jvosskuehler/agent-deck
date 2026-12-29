//! Fachkern des Agent Decks: alles, was man auf Papier nachrechnen kann.
//!
//! Kein Fenster, kein Win32, kein Tauri. Darum ist jedes Modul hier ohne laufendes
//! Panel testbar (`cargo test -p deck-core`), und die Hooks (`deck-hooks`) können es
//! benutzen, ohne die Oberfläche nachzuziehen.
//!
//! Die Module entsprechen den Python-Modulen der früheren Fassung (`deck/domain`,
//! `deck/claude`, `deck/i18n.py`). `field` liest fremdes JSON tolerant, `text` zählt in
//! Zeichen statt Bytes.

pub mod account_choice;
pub mod account_files;
pub mod account_limit;
pub mod account_list;
pub mod account_list_watch;
pub mod account_rules;
pub mod account_settle;
pub mod account_wait;
pub mod accounts;
pub mod accounts_view;
pub mod agent_flags;
pub mod api_stop;
pub mod model_limit;
pub mod appearance;
pub mod arrange;
pub mod attention;
pub mod auto_compact;
pub mod bind_store;
pub mod binding;
pub mod chats;
pub mod claude;
pub mod closed_chats;
pub mod config;
pub mod costs;
pub mod dib;
pub mod dictation;
pub mod crash_resume;
pub mod dock;
pub mod env;
pub mod field;
pub mod deck_settings;
pub mod deck_view;
pub mod front;
pub mod git_head;
pub mod autoscroll;
pub mod grid_move;
pub mod group_shadow;
pub mod i18n;
pub mod isotime;
pub mod liveness;
pub mod menu;
pub mod open_batch;
pub mod ordering;
pub mod orphans;
pub mod panel_motion;
pub mod panel_skin;
pub mod paths;
pub mod peek_wheel;
pub mod prompt_cache;
pub mod prompts;
pub mod query_end;
pub mod quiet_tile;
pub mod recent_sessions;
pub mod ref_sources;
pub mod remote;
pub mod reserve;
pub mod restore;
pub mod restore_plan;
pub mod screen_memory;
pub mod shortcuts;
pub mod slot_state;
pub mod standby;
pub mod standby_grip;
pub mod standby_hover;
pub mod standby_live;
pub mod standby_press;
pub mod standby_progress;
pub mod standby_view;
pub mod start_dir;
pub mod start_folders;
pub mod steady;
pub mod status_model;
pub mod status_glow;
pub mod sun;
pub mod sun_zone;
pub mod text;
pub mod tile_refs;
pub mod tooltip;
pub mod view;
pub mod view_accounts;
pub mod wsl;
pub mod wsl_launch;
pub mod update;
pub mod worker;
pub mod wt;
pub mod worktree_cleanup;
pub mod wt_spec;
pub mod zoom;
