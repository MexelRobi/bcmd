use clap::{Parser, Subcommand};
use crossterm::{
    cursor::MoveTo,
    event::{self, Event, KeyCode},
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, Clear as ClearScreen, ClearType, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
    Terminal,
};
use std::io::{self, Write};
use std::process::Command;
use std::time::Duration;

mod storage;
mod zsh;
use storage::Storage;
use zsh::ZshFile;

#[derive(Parser)]
#[command(name = "bcmd", about = "Manage your terminal commands as shortcuts")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Execute a saved shortcut command
    Run { shortcut: String },
    /// Create a new shortcut directly via CLI
    Create { shortcut: String, command: String },
    /// Delete a shortcut directly via CLI
    Delete { shortcut: String },
    /// List all shortcuts compactly in the terminal
    List,
    /// Open the ZSH alias editor directly
    Zsh,
    /// Import all bcmd shortcuts as ZSH aliases (non-interactive)
    ZshImport,
}

#[derive(PartialEq)]
enum AppState {
    MainList,
    DeleteConfirm,
    Help,
    ZshList,
    ZshDeleteConfirm,
    ZshHelp,
    ZshImportSelect,
}

/// Alternate Screen betreten wie nano/man/textual: der Hauptscreen mit
/// seiner History bleibt unberuehrt eingefroren, gearbeitet wird auf
/// einem frischen leeren Screen.
fn enter_clean_screen() {
    let mut stdout = io::stdout();
    let _ = execute!(
        stdout,
        EnterAlternateScreen,
        ClearScreen(ClearType::All),
        MoveTo(0, 0)
    );
    let _ = stdout.flush();
}

/// Alternate Screen verlassen: der Hauptscreen wird exakt wie vorher
/// wiederhergestellt - History intakt, keine Spur von bcmd.
fn leave_screen() {
    let mut stdout = io::stdout();
    let _ = execute!(stdout, LeaveAlternateScreen);
    let _ = stdout.flush();
}

/// Alle wartenden Eingabezeichen aus dem Terminal-Puffer verwerfen.
/// Sonst liest das Kindprozess (z.B. cabuu) Reste aus der TUI-Session
/// als erste Eingabe und reagiert falsch.
fn drain_input() {
    if enable_raw_mode().is_err() {
        return;
    }
    while event::poll(Duration::from_millis(0)).unwrap_or(false) {
        let _ = event::read();
    }
    let _ = disable_raw_mode();
}

fn execute_command(cmd_str: &str) {
    let shell = if cfg!(target_os = "windows") { "cmd" } else { "sh" };
    let flag = if cfg!(target_os = "windows") { "/C" } else { "-c" };

    // Befehl laeuft auf leeren Alternate Screen, Hauptscreen bleibt
    // mit voller History unveraendert eingefroren.
    enter_clean_screen();

    // Eingabepuffer leeren, damit das Kindprozess mit sauberem
    // stdin startet und keine Restzeichen als Eingabe sieht.
    drain_input();

    println!("\n--- Executing: {} ---", cmd_str);
    let mut child = Command::new(shell)
        .arg(flag)
        .arg(cmd_str)
        .spawn()
        .expect("Failed to execute process");
    let _ = child.wait();

    println!("\nPress Enter to return to menu...");
    let mut buffer = String::new();
    let _ = io::stdin().read_line(&mut buffer);

    // Zurueck auf den Hauptscreen: alles wie vorher, kein Rest vom
    // ausgefuehrten Befehl im Scrollback oder auf dem Screen.
    leave_screen();
}

/// Alias-Datei in nano oeffnen (sauberer Alternate Screen wie alles andere).
fn open_in_nano(path: &std::path::Path) {
    enter_clean_screen();
    drain_input();

    let mut child = match Command::new("nano").arg(path).spawn() {
        Ok(c) => c,
        Err(_) => {
            println!("ERROR: nano not found. Install nano or edit the file manually.");
            println!("Press Enter to return to menu...");
            let mut buffer = String::new();
            let _ = io::stdin().read_line(&mut buffer);
            leave_screen();
            return;
        }
    };
    let _ = child.wait();

    println!("\nPress Enter to return to menu...");
    let mut buffer = String::new();
    let _ = io::stdin().read_line(&mut buffer);

    leave_screen();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let mut storage = Storage::load();
    match cli.command {
        Some(Commands::Run { shortcut }) => {
            if let Some(cmd) = storage.shortcuts.get(&shortcut) {
                execute_command(cmd);
            } else {
                eprintln!("ERROR: Shortcut '{}' not found.", shortcut);
            }
        }
        Some(Commands::Create { shortcut, command }) => {
            storage.shortcuts.insert(shortcut.clone(), command);
            storage.save()?;
            println!("SUCCESS: Shortcut '{}' created successfully!", shortcut);
        }
        Some(Commands::Delete { shortcut }) => {
            if storage.shortcuts.remove(&shortcut).is_some() {
                storage.save()?;
                println!("DELETED: Shortcut '{}' removed.", shortcut);
            } else {
                println!("WARNING: Shortcut '{}' not found.", shortcut);
            }
        }
        Some(Commands::List) => {
            if storage.shortcuts.is_empty() {
                println!("No shortcuts saved yet.");
            } else {
                for (k, v) in &storage.shortcuts {
                    println!("{}: {}", k, v);
                }
            }
        }
        Some(Commands::Zsh) => {
            // Direkt in den ZSH-Editor springen (ohne Hauptmenue).
            loop {
                let action = run_zsh_editor(&mut storage)?;
                if action == "quit" {
                    break;
                }
            }
        }
        Some(Commands::ZshImport) => {
            // Nicht-interaktiver Voll-Import (bewusst expliziter CLI-Befehl).
            let mut zf = ZshFile::load();
            let mut count = 0;
            for (k, v) in &storage.shortcuts {
                zf.set(k, v);
                count += 1;
            }
            zf.save()?;
            let sourced = zf.ensure_sourced().unwrap_or(false);
            println!("IMPORTED: {} shortcuts as ZSH aliases.", count);
            if sourced {
                println!("NOTE: Added source line to ~/.zshrc (backup: ~/.zshrc.bak-bcmd).");
            }
            println!("Run 'source ~/.zshrc' or open a new terminal to use them.");
        }
        None => {
            loop {
                let action = run_tui(&mut storage)?;
                if action == "quit" {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn run_tui(storage: &mut Storage) -> Result<String, Box<dyn std::error::Error>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    // Alternate-Screen-Buffer frisch starten, keine alten Reste.
    terminal.clear()?;
    let mut list_state = ListState::default();
    list_state.select(Some(0));

    let mut app_state = AppState::MainList;
    let mut selected_key = String::new();
    let return_action;

    loop {
        terminal.draw(|f| {
            let size = f.size();
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(1), Constraint::Length(3)])
                .split(size);

            let items: Vec<ListItem> = storage.shortcuts.iter().map(|(k, v)| {
                let key = Span::styled(format!(" {:<10} ", k), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));
                let val = Span::styled(v, Style::default().fg(Color::White));
                ListItem::new(Line::from(vec![key, Span::styled(" -> ", Style::default().fg(Color::DarkGray)), val]))
            }).collect();

            let list_widget = List::new(items)
                .block(Block::default().title(" My CLI Shortcuts ".magenta().bold()).borders(Borders::ALL).border_style(Style::default().fg(Color::Rgb(100, 100, 255))))
                .highlight_style(Style::default().bg(Color::Rgb(40, 40, 80)).add_modifier(Modifier::BOLD));
            f.render_stateful_widget(list_widget, chunks[0], &mut list_state);

            let help_text = match app_state {
                AppState::MainList => " [Up/Down] Navigate | [Enter] Run | [c] Create | [e] Edit | [d] Delete | [z] ZSH Aliases | [h] Help | [q] Quit",
                AppState::DeleteConfirm => " Are you sure? [y] Yes | [n] No / Cancel",
                AppState::Help => " [Esc/q] Close Help",
                _ => "",
            };
            f.render_widget(Paragraph::new(help_text).block(Block::default().title(" Controls ".yellow()).borders(Borders::ALL).border_style(Style::default().fg(Color::DarkGray))), chunks[1]);
            if app_state == AppState::DeleteConfirm {
                let v_chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(40), Constraint::Length(7), Constraint::Percentage(40)]).split(size);
                let h_chunks = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)]).split(v_chunks[1]);
                let area = h_chunks[1];
                f.render_widget(Clear, area);
                let msg = format!("\n  Delete shortcut '{}'? [y/n]", selected_key);
                f.render_widget(Paragraph::new(msg).block(Block::default().title(" Confirmation ".red().bold()).borders(Borders::ALL).border_style(Style::default().fg(Color::Red))), area);
            }

            if app_state == AppState::Help {
                let v_chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(25), Constraint::Length(12), Constraint::Percentage(25)]).split(size);
                let h_chunks = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)]).split(v_chunks[1]);
                let area = h_chunks[1];
                f.render_widget(Clear, area);
                let help_content = vec![
                    Line::from(vec!["bcmd - Bookmark CLI Commands".magenta().bold()]),
                    Line::from("  c     -> Open creation input"),
                    Line::from("  e     -> Edit selected shortcut"),
                    Line::from("  d     -> Delete selected shortcut"),
                    Line::from("  z     -> Open ZSH alias editor"),
                    Line::from("  Enter -> Run selected shortcut instantly"),
                ];
                f.render_widget(Paragraph::new(help_content).block(Block::default().title(" Quick Help ".yellow()).borders(Borders::ALL).border_style(Style::default().fg(Color::Yellow))), area);
            }
        })?;

        if let Event::Key(key) = event::read()? {
            match app_state {
                AppState::MainList => match key.code {
                    KeyCode::Char('q') => { return_action = String::from("quit"); break; }
                    KeyCode::Char('h') => app_state = AppState::Help,
                    KeyCode::Char('c') => { return_action = String::from("create"); break; }
                    KeyCode::Char('z') => { return_action = String::from("zsh"); break; }
                    KeyCode::Char('e') => {
                        if let Some(index) = list_state.selected() {
                            if let Some(k) = storage.shortcuts.keys().nth(index).cloned() {
                                selected_key = k;
                                return_action = String::from("edit");
                                break;
                            }
                        }
                    }
                    KeyCode::Up => { let i = match list_state.selected() { Some(i) => if i == 0 { storage.shortcuts.len().saturating_sub(1) } else { i - 1 }, None => 0 }; list_state.select(Some(i)); }
                    KeyCode::Down => { let i = match list_state.selected() { Some(i) => if i >= storage.shortcuts.len().saturating_sub(1) { 0 } else { i + 1 }, None => 0 }; list_state.select(Some(i)); }
                    KeyCode::Char('d') => { if let Some(index) = list_state.selected() { if let Some(k) = storage.shortcuts.keys().nth(index).cloned() { selected_key = k; app_state = AppState::DeleteConfirm; } } }
                    KeyCode::Enter => {
                        if let Some(index) = list_state.selected() {
                            if let Some(cmd) = storage.shortcuts.values().nth(index).cloned() {
                                disable_raw_mode()?;
                                execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
                                terminal.show_cursor()?;
                                execute_command(&cmd);
                                return_action = String::from("reload");
                                break;
                            }
                        }
                    }
                    _ => {}
                },
                AppState::DeleteConfirm => match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => { storage.shortcuts.remove(&selected_key); storage.save()?; app_state = AppState::MainList; }
                    KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => app_state = AppState::MainList,
                    _ => {}
                },
                AppState::Help => match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => app_state = AppState::MainList,
                    _ => {}
                },
                _ => {}
            }
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    if return_action == "create" {
        // Prompts auf leeren Alternate Screen, Hauptscreen bleibt
        // mit History unberuehrt eingefroren.
        enter_clean_screen();
        drain_input();

        print!("\nEnter Shortcut Key (e.g. gs): ");
        io::stdout().flush()?;
        let mut shortcut = String::new();
        io::stdin().read_line(&mut shortcut)?;

        print!("Enter Full Command (e.g. git status): ");
        io::stdout().flush()?;
        let mut command = String::new();
        io::stdin().read_line(&mut command)?;

        let sc_trimmed = shortcut.trim().to_string();
        let cmd_trimmed = command.trim().to_string();

        if !sc_trimmed.is_empty() && !cmd_trimmed.is_empty() {
            storage.shortcuts.insert(sc_trimmed, cmd_trimmed);
            storage.save()?;
        }

        // Zurueck auf den Hauptscreen: keine Spur von den Prompts.
        leave_screen();
        return Ok(String::from("reload"));
    }

    if return_action == "edit" {
        if let Some(old_cmd) = storage.shortcuts.get(&selected_key).cloned() {
            // Prompts auf leeren Alternate Screen, Hauptscreen bleibt
            // mit History unberuehrt eingefroren.
            enter_clean_screen();
            drain_input();

            print!("\nEditing '{}'\n", selected_key);
            print!("New key (Enter = keep '{}'): ", selected_key);
            io::stdout().flush()?;
            let mut new_key = String::new();
            io::stdin().read_line(&mut new_key)?;

            print!("New command (Enter = keep): ");
            io::stdout().flush()?;
            let mut new_cmd = String::new();
            io::stdin().read_line(&mut new_cmd)?;

            let new_key_trimmed = new_key.trim().to_string();
            let new_cmd_trimmed = new_cmd.trim().to_string();

            let final_key = if new_key_trimmed.is_empty() { selected_key.clone() } else { new_key_trimmed };
            let final_cmd = if new_cmd_trimmed.is_empty() { old_cmd } else { new_cmd_trimmed };

            if final_key != selected_key {
                storage.shortcuts.remove(&selected_key);
            }
            storage.shortcuts.insert(final_key, final_cmd);
            storage.save()?;

            // Zurueck auf den Hauptscreen: keine Spur von den Prompts.
            leave_screen();
        }
        return Ok(String::from("reload"));
    }

    if return_action == "zsh" {
        // ZSH-Editor als eigener Screen, danach zurueck ins Hauptmenue.
        loop {
            let action = run_zsh_editor(storage)?;
            if action == "quit" || action == "back" {
                break;
            }
        }
        return Ok(String::from("reload"));
    }

    Ok(return_action)
}

/// Eigenstaendiger TUI-Screen fuer den ZSH-Alias-Editor.
/// Gibt "back" zurueck, wenn der User ins Hauptmenue will.
fn run_zsh_editor(storage: &mut Storage) -> Result<String, Box<dyn std::error::Error>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut zf = ZshFile::load();
    let mut list_state = ListState::default();
    list_state.select(Some(0));

    let mut app_state = AppState::ZshList;
    // Zeilenindex der markierten Alias-Zeile in der Datei.
    let mut selected_idx: usize = 0;
    let mut status_msg: Option<String> = None;

    // Import-Auswahl: pro bcmd-Shortcut ein Toggle (alle standardmaessig
    // markiert, per Space abwaehlen).
    let shortcut_keys: Vec<String> = storage.shortcuts.keys().cloned().collect();
    let mut import_toggles: Vec<bool> = vec![true; shortcut_keys.len()];
    let mut import_cursor: usize = 0;

    let return_action;

    loop {
        terminal.draw(|f| {
            let size = f.size();
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(1), Constraint::Length(3)])
                .split(size);

            if app_state == AppState::ZshImportSelect {
                // Auswahlliste der bcmd-Shortcuts mit Checkboxen.
                let items: Vec<ListItem> = shortcut_keys.iter().enumerate().map(|(i, k)| {
                    let checked = import_toggles.get(i).copied().unwrap_or(false);
                    let box_str = if checked { "[x]" } else { "[ ]" };
                    let box_span = Span::styled(
                        format!(" {} ", box_str),
                        Style::default().fg(if checked { Color::Green } else { Color::DarkGray }).add_modifier(Modifier::BOLD),
                    );
                    let key = Span::styled(format!(" {:<12} ", k), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));
                    let val = Span::styled(
                        storage.shortcuts.get(k).cloned().unwrap_or_default(),
                        Style::default().fg(Color::White),
                    );
                    ListItem::new(Line::from(vec![box_span, key, Span::styled(" -> ", Style::default().fg(Color::DarkGray)), val]))
                }).collect();

                let sel_count = import_toggles.iter().filter(|t| **t).count();
                let title = format!(" Import bcmd shortcuts -> {} ({}/{}) ", zf.path.display(), sel_count, shortcut_keys.len());
                let mut import_state = ListState::default();
                import_state.select(Some(import_cursor));
                let list_widget = List::new(items)
                    .block(Block::default().title(title.yellow().bold()).borders(Borders::ALL).border_style(Style::default().fg(Color::Rgb(200, 160, 60))))
                    .highlight_style(Style::default().bg(Color::Rgb(70, 60, 20)).add_modifier(Modifier::BOLD));
                f.render_stateful_widget(list_widget, chunks[0], &mut import_state);

                let help = " [Up/Down] Navigate | [Space] Toggle | [a] Toggle all | [Enter] Import selected | [Esc/q] Cancel";
                f.render_widget(Paragraph::new(help).block(Block::default().title(" Controls ".yellow()).borders(Borders::ALL).border_style(Style::default().fg(Color::DarkGray))), chunks[1]);
                return;
            }

            let aliases = zf.alias_list();
            let items: Vec<ListItem> = aliases.iter().map(|(_, name, value)| {
                let key = Span::styled(format!(" {:<14} ", name), Style::default().fg(Color::Green).add_modifier(Modifier::BOLD));
                let val = Span::styled(value, Style::default().fg(Color::White));
                ListItem::new(Line::from(vec![key, Span::styled(" -> ", Style::default().fg(Color::DarkGray)), val]))
            }).collect();

            let title = format!(" ZSH Aliases ({}) ", zf.path.display());
            let list_widget = List::new(items)
                .block(Block::default().title(title.cyan().bold()).borders(Borders::ALL).border_style(Style::default().fg(Color::Rgb(80, 200, 120))))
                .highlight_style(Style::default().bg(Color::Rgb(30, 70, 40)).add_modifier(Modifier::BOLD));
            f.render_stateful_widget(list_widget, chunks[0], &mut list_state);

            let help_text = match app_state {
                AppState::ZshList => {
                    if let Some(msg) = &status_msg {
                        format!(" {}", msg)
                    } else {
                        " [Up/Down] Navigate | [e] Edit | [a] Add | [d] Delete | [i] Import from bcmd | [n] nano | [?] Help | [Esc/q] Back".to_string()
                    }
                }
                AppState::ZshDeleteConfirm => " Delete this alias? [y] Yes | [n] No / Cancel".to_string(),
                AppState::ZshHelp => " [Esc/q] Close Help".to_string(),
                _ => String::new(),
            };
            let help_block = Block::default().title(" Controls ".yellow()).borders(Borders::ALL).border_style(Style::default().fg(Color::DarkGray));
            f.render_widget(Paragraph::new(help_text).block(help_block), chunks[1]);

            if app_state == AppState::ZshDeleteConfirm {
                let v_chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(40), Constraint::Length(7), Constraint::Percentage(40)]).split(size);
                let h_chunks = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)]).split(v_chunks[1]);
                let area = h_chunks[1];
                f.render_widget(Clear, area);
                let name = zf.alias_list().iter().find(|(i, _, _)| *i == selected_idx).map(|(_, n, _)| n.clone()).unwrap_or_default();
                let msg = format!("\n  Delete alias '{}'? [y/n]", name);
                f.render_widget(Paragraph::new(msg).block(Block::default().title(" Confirmation ".red().bold()).borders(Borders::ALL).border_style(Style::default().fg(Color::Red))), area);
            }

            if app_state == AppState::ZshHelp {
                let v_chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Percentage(25), Constraint::Length(13), Constraint::Percentage(25)]).split(size);
                let h_chunks = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(20), Constraint::Percentage(60), Constraint::Percentage(20)]).split(v_chunks[1]);
                let area = h_chunks[1];
                f.render_widget(Clear, area);
                let help_content = vec![
                    Line::from(vec!["bcmd - ZSH Alias Editor".magenta().bold()]),
                    Line::from("  a     -> Add a new alias"),
                    Line::from("  e     -> Edit selected alias"),
                    Line::from("  d     -> Delete selected alias"),
                    Line::from("  i     -> Import bcmd shortcuts (choose which ones)"),
                    Line::from("  n     -> Open file in nano"),
                    Line::from("  Esc/q -> Back to main menu"),
                ];
                f.render_widget(Paragraph::new(help_content).block(Block::default().title(" Quick Help ".yellow()).borders(Borders::ALL).border_style(Style::default().fg(Color::Yellow))), area);
            }
        })?;

        if let Event::Key(key) = event::read()? {
            // Import-Auswahl hat eigene Tastenbelegung.
            if app_state == AppState::ZshImportSelect {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => app_state = AppState::ZshList,
                    KeyCode::Up => {
                        import_cursor = if import_cursor == 0 { shortcut_keys.len().saturating_sub(1) } else { import_cursor - 1 };
                    }
                    KeyCode::Down => {
                        let len = shortcut_keys.len();
                        import_cursor = if import_cursor >= len.saturating_sub(1) { 0 } else { import_cursor + 1 };
                    }
                    KeyCode::Char(' ') => {
                        if let Some(t) = import_toggles.get_mut(import_cursor) {
                            *t = !*t;
                        }
                    }
                    KeyCode::Char('a') => {
                        let all_on = import_toggles.iter().all(|t| *t);
                        for t in &mut import_toggles {
                            *t = !all_on;
                        }
                    }
                    KeyCode::Enter => {
                        let mut count = 0;
                        for (i, k) in shortcut_keys.iter().enumerate() {
                            if import_toggles.get(i).copied().unwrap_or(false) {
                                if let Some(v) = storage.shortcuts.get(k) {
                                    zf.set(k, v);
                                    count += 1;
                                }
                            }
                        }
                        if count > 0 {
                            zf.save()?;
                            let sourced = zf.ensure_sourced().unwrap_or(false);
                            status_msg = Some(format!(
                                " Imported {}/{} shortcuts.{}",
                                count,
                                shortcut_keys.len(),
                                if sourced { " Source line added to ~/.zshrc." } else { "" }
                            ));
                        } else {
                            status_msg = Some(" Nothing selected - nothing imported.".to_string());
                        }
                        app_state = AppState::ZshList;
                    }
                    _ => {}
                }
                continue;
            }

            match app_state {
                AppState::ZshList => match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => { return_action = String::from("back"); break; }
                    KeyCode::Char('?') | KeyCode::Char('h') => app_state = AppState::ZshHelp,
                    KeyCode::Char('a') => { return_action = String::from("zsh_create"); break; }
                    KeyCode::Char('n') => { return_action = String::from("zsh_nano"); break; }
                    KeyCode::Char('i') => {
                        if shortcut_keys.is_empty() {
                            status_msg = Some(" No bcmd shortcuts to import.".to_string());
                        } else {
                            // Auswahl frisch auf alle markiert zuruecksetzen.
                            import_toggles = vec![true; shortcut_keys.len()];
                            import_cursor = 0;
                            status_msg = None;
                            app_state = AppState::ZshImportSelect;
                        }
                    }
                    KeyCode::Char('e') => {
                        let aliases = zf.alias_list();
                        if let Some(sel) = list_state.selected() {
                            if let Some((idx, _, _)) = aliases.get(sel) {
                                selected_idx = *idx;
                                return_action = String::from("zsh_edit");
                                break;
                            }
                        }
                    }
                    KeyCode::Char('d') => {
                        let aliases = zf.alias_list();
                        if let Some(sel) = list_state.selected() {
                            if let Some((idx, _, _)) = aliases.get(sel) {
                                selected_idx = *idx;
                                app_state = AppState::ZshDeleteConfirm;
                            }
                        }
                    }
                    KeyCode::Up => {
                        let len = zf.alias_list().len();
                        let i = match list_state.selected() { Some(i) => if i == 0 { len.saturating_sub(1) } else { i - 1 }, None => 0 };
                        list_state.select(Some(i));
                        status_msg = None;
                    }
                    KeyCode::Down => {
                        let len = zf.alias_list().len();
                        let i = match list_state.selected() { Some(i) => if i >= len.saturating_sub(1) { 0 } else { i + 1 }, None => 0 };
                        list_state.select(Some(i));
                        status_msg = None;
                    }
                    _ => {}
                },
                AppState::ZshDeleteConfirm => match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        zf.remove_line(selected_idx);
                        zf.save()?;
                        app_state = AppState::ZshList;
                        status_msg = Some(" Alias deleted.".to_string());
                    }
                    KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => app_state = AppState::ZshList,
                    _ => {}
                },
                AppState::ZshHelp => match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => app_state = AppState::ZshList,
                    _ => {}
                },
                _ => {}
            }
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    if return_action == "zsh_create" {
        enter_clean_screen();
        drain_input();

        print!("\nEnter alias name (e.g. gs): ");
        io::stdout().flush()?;
        let mut name = String::new();
        io::stdin().read_line(&mut name)?;

        print!("Enter command (e.g. git status): ");
        io::stdout().flush()?;
        let mut cmd = String::new();
        io::stdin().read_line(&mut cmd)?;

        let name_t = name.trim().to_string();
        let cmd_t = cmd.trim().to_string();

        if !name_t.is_empty() && !cmd_t.is_empty() {
            if zsh::valid_alias_name(&name_t) {
                zf.set(&name_t, &cmd_t);
                zf.save()?;
                let _ = zf.ensure_sourced();
            } else {
                eprintln!("Invalid alias name: '{}'", name_t);
                let _ = io::stdin().read_line(&mut String::new());
            }
        }

        leave_screen();
        return Ok(String::from("reload"));
    }

    if return_action == "zsh_edit" {
        if let Some(old_val) = zf.get_by_line(selected_idx) {
            enter_clean_screen();
            drain_input();

            let name = zf.alias_list().iter().find(|(i, _, _)| *i == selected_idx).map(|(_, n, _)| n.clone()).unwrap_or_default();
            print!("\nEditing alias '{}'\n", name);
            print!("New name (Enter = keep '{}'): ", name);
            io::stdout().flush()?;
            let mut new_name = String::new();
            io::stdin().read_line(&mut new_name)?;

            print!("New command (Enter = keep): ");
            io::stdout().flush()?;
            let mut new_cmd = String::new();
            io::stdin().read_line(&mut new_cmd)?;

            let new_name_t = new_name.trim().to_string();
            let new_cmd_t = new_cmd.trim().to_string();

            let final_name = if new_name_t.is_empty() { name.clone() } else { new_name_t };
            let final_cmd = if new_cmd_t.is_empty() { old_val } else { new_cmd_t };

            if zsh::valid_alias_name(&final_name) {
                if final_name != name {
                    zf.remove_line(selected_idx);
                }
                zf.set(&final_name, &final_cmd);
                zf.save()?;
            } else {
                eprintln!("Invalid alias name: '{}'", final_name);
                let _ = io::stdin().read_line(&mut String::new());
            }

            leave_screen();
        }
        return Ok(String::from("reload"));
    }

    if return_action == "zsh_nano" {
        open_in_nano(&zf.path);
        return Ok(String::from("reload"));
    }

    Ok(return_action)
}
