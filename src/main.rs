use std::collections::HashMap;

use dashmap::DashMap;
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer, LspService, Server};

struct Backend {
    client: Client,
    documents: DashMap<Url, String>,
}

fn is_symbol_char(c: char) -> bool {
    c.is_alphanumeric() || "-_?!*+<>=&#@~/".contains(c)
}

fn word_at_position(text: &str, pos: Position) -> Option<String> {
    let line = text.lines().nth(pos.line as usize)?;
    let byte_offset = line
        .char_indices()
        .nth(pos.character as usize)
        .map(|(i, _)| i)?;
    let start = line[..byte_offset]
        .rfind(|c| !is_symbol_char(c))
        .map(|i| i + 1)
        .unwrap_or(0);
    let end = line[byte_offset..]
        .find(|c: char| !is_symbol_char(c))
        .map(|i| byte_offset + i)
        .unwrap_or(line.len());
    let word = &line[start..end];
    if word.is_empty() {
        None
    } else {
        Some(word.to_string())
    }
}

fn find_all_occurrences(text: &str, old: &str, new_name: &str) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        let mut search_start = 0;
        while search_start < line.len() {
            match line[search_start..].find(old) {
                None => break,
                Some(rel) => {
                    let abs = search_start + rel;
                    let after = abs + old.len();
                    // Don't want to match substrings inside words, check boundaries
                    let at_word_boundary_left =
                        abs == 0 || !is_symbol_char(line[..abs].chars().last().unwrap());
                    let at_word_boundary_right = after >= line.len()
                        || !is_symbol_char(line[after..].chars().next().unwrap());
                    if at_word_boundary_left && at_word_boundary_right {
                        edits.push(TextEdit {
                            range: Range {
                                start: Position {
                                    line: line_idx as u32,
                                    character: abs as u32,
                                },
                                end: Position {
                                    line: line_idx as u32,
                                    character: after as u32,
                                },
                            },
                            new_text: new_name.to_string(),
                        });
                    }
                    search_start = abs + old.len().max(1);
                }
            }
        }
    }
    edits
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, _params: InitializeParams) -> Result<InitializeResult> {
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                rename_provider: Some(OneOf::Left(true)),
                ..Default::default()
            },
            server_info: Default::default(),
        })
    }

    async fn initialized(&self, _params: InitializedParams) {
        self.client
            .show_message(MessageType::INFO, "Hello from the Elisp Watchtower!")
            .await;
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        self.client
            .log_message(
                MessageType::INFO,
                format!("Opened: {}", params.text_document.uri),
            )
            .await;
        self.documents
            .insert(params.text_document.uri, params.text_document.text);
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        if let Some(change) = params.content_changes.into_iter().last() {
            self.client
                .log_message(
                    MessageType::INFO,
                    format!("Received a change of {} bytes", change.text.len()),
                )
                .await;
            self.documents.insert(params.text_document.uri, change.text);
        }
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        let uri = params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let old_name = match self.documents.get(&uri) {
            None => return Ok(None),
            Some(text) => match word_at_position(&text, pos) {
                None => return Ok(None),
                Some(w) => w,
            },
        };
        let mut changes = HashMap::new();
        for entry in self.documents.iter() {
            let edits = find_all_occurrences(&entry.value(), &old_name, &params.new_name);
            if !edits.is_empty() {
                changes.insert(entry.key().clone(), edits);
            }
        }
        Ok(Some(WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        }))
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }
}

#[tokio::main]
async fn main() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::new(|client| Backend {
        client: client,
        documents: DashMap::new(),
    });
    Server::new(stdin, stdout, socket).serve(service).await;
}
