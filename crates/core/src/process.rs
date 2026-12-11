//! Recognising the game by its program name.

/// The game's program is expected to be `ROB RUN.exe` (its data folder is
/// `ROB RUN_Data`). ASSUMPTION until checked on a real install; spacing and
/// letter case are ignored to be safe.
pub fn is_game_exe(name: &str) -> bool {
    let n: String = name.chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect::<String>().to_ascii_lowercase();
    n == "robrun.exe"
}

#[cfg(test)]
mod tests {
    use super::is_game_exe;

    #[test]
    fn matches_the_game_and_nothing_else() {
        assert!(is_game_exe("ROB RUN.exe"));
        assert!(is_game_exe("RobRun.exe"));
        assert!(!is_game_exe("rob-run-helper.exe"));
        assert!(!is_game_exe("ROB RUN_Data"));
        assert!(!is_game_exe("UnityCrashHandler64.exe"));
    }
}
