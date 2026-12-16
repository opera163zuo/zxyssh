use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::State;

use crate::storage::{crypto::Crypto, Database};

const HISTORY_PREFIX: &str = "terminal_history:v1:";
const COMMANDS_KEY: &str = "terminal_commands:v1";
const MAX_HISTORY_ENTRIES: usize = 500;
const MAX_COMMAND_BYTES: usize = 8 * 1024;
const MAX_HISTORY_BYTES: usize = 512 * 1024;
const MAX_COMMAND_GROUPS: usize = 32;
const MAX_SAVED_COMMANDS: usize = 500;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalHistoryRequest {
    scope: String,
    command: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalHistoryResponse {
    commands: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalQuickCommand {
    pub id: String,
    pub name: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalQuickCommandGroup {
    pub id: String,
    pub name: String,
    #[serde(default = "default_command_scope")]
    pub scope: String,
    pub commands: Vec<TerminalQuickCommand>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCommandsSaveRequest {
    groups: Vec<TerminalQuickCommandGroup>,
}

fn setting_key(scope: &str) -> Result<String, String> {
    if scope.is_empty()
        || scope.len() > 256
        || scope.chars().any(|character| character.is_control())
    {
        return Err("Invalid terminal history scope".to_string());
    }
    Ok(format!("{HISTORY_PREFIX}{scope}"))
}

fn default_command_scope() -> String {
    "global".to_string()
}

fn validate_command_groups(groups: &[TerminalQuickCommandGroup]) -> Result<(), String> {
    if groups.len() > MAX_COMMAND_GROUPS {
        return Err("Too many terminal command groups".to_string());
    }
    let mut command_count = 0usize;
    for group in groups {
        if group.id.is_empty()
            || group.id.len() > 128
            || group.scope.is_empty()
            || group.scope.len() > 256
            || group.scope.chars().any(char::is_control)
            || group.name.trim().is_empty()
            || group.name.len() > 256
        {
            return Err("Invalid terminal command group".to_string());
        }
        command_count += group.commands.len();
        if command_count > MAX_SAVED_COMMANDS {
            return Err("Too many saved terminal commands".to_string());
        }
        for command in &group.commands {
            if command.id.is_empty()
                || command.id.len() > 128
                || command.name.trim().is_empty()
                || command.name.len() > 256
                || command.command.trim().is_empty()
                || command.command.len() > MAX_COMMAND_BYTES
            {
                return Err("Invalid saved terminal command".to_string());
            }
        }
    }
    Ok(())
}

fn load_command_groups(database: &Database) -> Result<Vec<TerminalQuickCommandGroup>, String> {
    let Some(value) = database
        .get_setting(COMMANDS_KEY)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let Some(ciphertext) = value.strip_prefix("enc:v1:") else {
        return Err("Saved terminal commands are not encrypted; refusing to read them".to_string());
    };
    let plaintext = Crypto::device()
        .map_err(|error| error.to_string())?
        .decrypt_base64(ciphertext)
        .map_err(|error| error.to_string())?;
    let groups: Vec<TerminalQuickCommandGroup> = serde_json::from_slice(&plaintext)
        .map_err(|error| format!("Invalid encrypted terminal commands: {error}"))?;
    validate_command_groups(&groups)?;
    Ok(groups)
}

fn save_command_groups(
    database: &Database,
    groups: &[TerminalQuickCommandGroup],
) -> Result<(), String> {
    validate_command_groups(groups)?;
    let plaintext = serde_json::to_vec(groups).map_err(|error| error.to_string())?;
    if plaintext.len() > MAX_HISTORY_BYTES {
        return Err("Saved terminal commands exceed the storage limit".to_string());
    }
    let ciphertext = Crypto::device()
        .map_err(|error| error.to_string())?
        .encrypt_base64(&plaintext)
        .map_err(|error| error.to_string())?;
    database
        .set_setting(COMMANDS_KEY, &format!("enc:v1:{ciphertext}"))
        .map_err(|error| error.to_string())
}

fn load_history(database: &Database, key: &str) -> Result<Vec<String>, String> {
    let Some(value) = database
        .get_setting(key)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let Some(ciphertext) = value.strip_prefix("enc:v1:") else {
        return Err("Terminal history is not encrypted; refusing to read it".to_string());
    };
    let plaintext = Crypto::device()
        .map_err(|error| error.to_string())?
        .decrypt_base64(ciphertext)
        .map_err(|error| error.to_string())?;
    let commands: Vec<String> = serde_json::from_slice(&plaintext)
        .map_err(|error| format!("Invalid encrypted terminal history: {error}"))?;
    if commands.len() > MAX_HISTORY_ENTRIES
        || commands
            .iter()
            .any(|command| command.len() > MAX_COMMAND_BYTES)
    {
        return Err("Stored terminal history exceeds its size limit".to_string());
    }
    Ok(commands)
}

fn save_history(database: &Database, key: &str, commands: &[String]) -> Result<(), String> {
    let plaintext = serde_json::to_vec(commands).map_err(|error| error.to_string())?;
    if plaintext.len() > MAX_HISTORY_BYTES {
        return Err("Terminal history exceeds its storage limit".to_string());
    }
    let ciphertext = Crypto::device()
        .map_err(|error| error.to_string())?
        .encrypt_base64(&plaintext)
        .map_err(|error| error.to_string())?;
    database
        .set_setting(key, &format!("enc:v1:{ciphertext}"))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn terminal_commands_get(
    database: State<'_, Arc<Database>>,
) -> Result<Vec<TerminalQuickCommandGroup>, String> {
    load_command_groups(&database)
}

#[tauri::command]
pub fn terminal_commands_save(
    database: State<'_, Arc<Database>>,
    request: TerminalCommandsSaveRequest,
) -> Result<(), String> {
    save_command_groups(&database, &request.groups)
}

#[tauri::command]
pub fn terminal_history_get(
    database: State<'_, Arc<Database>>,
    request: TerminalHistoryRequest,
) -> Result<TerminalHistoryResponse, String> {
    let key = setting_key(&request.scope)?;
    Ok(TerminalHistoryResponse {
        commands: load_history(&database, &key)?,
    })
}

#[tauri::command]
pub fn terminal_history_record(
    database: State<'_, Arc<Database>>,
    request: TerminalHistoryRequest,
) -> Result<TerminalHistoryResponse, String> {
    let command = request
        .command
        .filter(|command| !command.trim().is_empty())
        .ok_or_else(|| "Cannot save an empty terminal command".to_string())?;
    if command.len() > MAX_COMMAND_BYTES {
        return Err("Terminal command exceeds the 8 KiB limit".to_string());
    }
    let key = setting_key(&request.scope)?;
    let mut commands = load_history(&database, &key)?;
    if commands.last() != Some(&command) {
        commands.push(command);
        commands.truncate(MAX_HISTORY_ENTRIES);
    }
    save_history(&database, &key, &commands)?;
    Ok(TerminalHistoryResponse { commands })
}

#[tauri::command]
pub fn terminal_history_clear(
    database: State<'_, Arc<Database>>,
    request: TerminalHistoryRequest,
) -> Result<(), String> {
    let key = setting_key(&request.scope)?;
    save_history(&database, &key, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn history_round_trips_encrypted_and_is_bounded() {
        let directory = tempdir().unwrap();
        let database = Database::new_at(directory.path().join("terminal.db")).unwrap();
        let key = setting_key("server:test").unwrap();
        let commands = vec!["printf safe".to_string()];

        save_history(&database, &key, &commands).unwrap();
        let stored = database.get_setting(&key).unwrap().unwrap();
        assert!(stored.starts_with("enc:v1:"));
        assert!(!stored.contains("printf safe"));
        assert_eq!(load_history(&database, &key).unwrap(), commands);
    }

    #[test]
    fn quick_commands_round_trip_encrypted() {
        let directory = tempdir().unwrap();
        let database = Database::new_at(directory.path().join("terminal.db")).unwrap();
        let groups = vec![TerminalQuickCommandGroup {
            id: "group-1".into(),
            name: "Diagnostics".into(),
            scope: "global".into(),
            commands: vec![TerminalQuickCommand {
                id: "command-1".into(),
                name: "Show working directory".into(),
                command: "pwd".into(),
            }],
        }];

        save_command_groups(&database, &groups).unwrap();
        let stored = database.get_setting(COMMANDS_KEY).unwrap().unwrap();
        assert!(stored.starts_with("enc:v1:"));
        assert!(!stored.contains("Diagnostics"));
        assert!(!stored.contains("pwd"));
        assert_eq!(load_command_groups(&database).unwrap(), groups);
    }

    #[test]
    fn quick_command_limits_are_enforced() {
        let too_many = (0..=MAX_COMMAND_GROUPS)
            .map(|index| TerminalQuickCommandGroup {
                id: format!("group-{index}"),
                name: format!("Group {index}"),
                scope: "global".into(),
                commands: Vec::new(),
            })
            .collect::<Vec<_>>();
        assert!(validate_command_groups(&too_many)
            .unwrap_err()
            .contains("Too many"));

        let oversized = vec![TerminalQuickCommandGroup {
            id: "group-1".into(),
            name: "Group".into(),
            scope: "global".into(),
            commands: vec![TerminalQuickCommand {
                id: "command-1".into(),
                name: "Too long".into(),
                command: "x".repeat(MAX_COMMAND_BYTES + 1),
            }],
        }];
        assert!(validate_command_groups(&oversized).is_err());
    }

    #[test]
    fn invalid_scopes_and_oversized_commands_are_rejected() {
        assert!(setting_key("").is_err());
        assert!(setting_key("server:\nsecret").is_err());

        let directory = tempdir().unwrap();
        let database = Database::new_at(directory.path().join("terminal.db")).unwrap();
        let error = terminal_history_record_inner(
            &database,
            "server:test",
            &"x".repeat(MAX_COMMAND_BYTES + 1),
        )
        .unwrap_err();
        assert!(error.contains("8 KiB"));
    }

    fn terminal_history_record_inner(
        database: &Database,
        scope: &str,
        command: &str,
    ) -> Result<(), String> {
        if command.len() > MAX_COMMAND_BYTES {
            return Err("Terminal command exceeds the 8 KiB limit".to_string());
        }
        let key = setting_key(scope)?;
        let mut commands = load_history(database, &key)?;
        commands.push(command.to_string());
        commands.truncate(MAX_HISTORY_ENTRIES);
        save_history(database, &key, &commands)
    }
}
