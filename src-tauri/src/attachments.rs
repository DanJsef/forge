use std::{
    io::Read,
    path::{Path, PathBuf},
};

use forge_core::{
    AddAttachment, Attachment, AttachmentMutation, CoreError, ErrorCode, ForgeStore, GetAttachment, ListAttachments,
    RemoveAttachment,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::{AppState, emit_committed, run_blocking};

const ATTACHMENT_TEXT_PREVIEW_MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddAttachmentItem {
    pub request_key: String,
    pub source_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddAttachments {
    pub ticket_ref: String,
    pub items: Vec<AddAttachmentItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AddAttachmentOutcome {
    Added {
        source_path: String,
        file_name: String,
        attachment: Attachment,
    },
    Failed {
        source_path: String,
        file_name: String,
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttachmentTextPreview {
    pub content: String,
    pub truncated: bool,
}

fn attachment_file_name(source_path: &str) -> String {
    Path::new(source_path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(source_path)
        .to_owned()
}

fn missing_file_error(name: &str) -> CoreError {
    CoreError {
        code: ErrorCode::NotFound,
        message: format!("The stored file for '{name}' is missing or unreadable."),
        details: json!({ "name": name }),
        retryable: false,
    }
}

fn open_stored_attachment(
    store: &ForgeStore,
    request: GetAttachment,
) -> Result<(Attachment, std::fs::File), CoreError> {
    let attachment = store.get_attachment(request)?;
    let file = std::fs::File::open(&attachment.stored_path).map_err(|_| missing_file_error(&attachment.name))?;
    let metadata = file.metadata().map_err(|_| missing_file_error(&attachment.name))?;
    if !metadata.is_file() {
        return Err(missing_file_error(&attachment.name));
    }
    Ok((attachment, file))
}

pub(crate) fn add_attachments_in_store(
    store: &ForgeStore,
    request: AddAttachments,
) -> (Vec<AddAttachmentOutcome>, bool) {
    let mut outcomes = Vec::with_capacity(request.items.len());
    let mut any_committed = false;
    for item in request.items {
        let file_name = attachment_file_name(&item.source_path);
        match store.add_attachment(AddAttachment {
            request_key: item.request_key,
            ticket_ref: request.ticket_ref.clone(),
            source_path: item.source_path.clone(),
        }) {
            Ok(mutation) => {
                any_committed |= mutation.changed && !mutation.replayed;
                outcomes.push(AddAttachmentOutcome::Added {
                    source_path: item.source_path,
                    file_name,
                    attachment: mutation.attachment,
                });
            }
            Err(error) => {
                outcomes.push(AddAttachmentOutcome::Failed {
                    source_path: item.source_path,
                    file_name,
                    code: error.code,
                    message: error.message,
                });
            }
        }
    }
    (outcomes, any_committed)
}

pub(crate) fn prepare_attachments_dir(data_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = data_dir.join("attachments");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

pub(crate) fn scope_asset_protocol(scope: &tauri::fs::Scope, attachments_dir: &Path) -> tauri::Result<()> {
    scope.allow_directory(attachments_dir, false)
}

pub(crate) fn check_attachment_file_in_store(store: &ForgeStore, request: GetAttachment) -> Result<(), CoreError> {
    let (attachment, mut file) = open_stored_attachment(store, request)?;
    if attachment.media_type == "application/pdf" {
        let mut header = [0u8; 5];
        if file.read_exact(&mut header).is_err() || &header != b"%PDF-" {
            return Err(CoreError {
                code: ErrorCode::InvalidInput,
                message: format!("'{}' is not a valid PDF file.", attachment.name),
                details: json!({ "name": attachment.name }),
                retryable: false,
            });
        }
    }
    Ok(())
}

pub(crate) fn resolve_stored_attachment_path(store: &ForgeStore, request: GetAttachment) -> Result<PathBuf, CoreError> {
    let (attachment, _) = open_stored_attachment(store, request)?;
    Ok(PathBuf::from(attachment.stored_path))
}

pub(crate) fn read_attachment_text_in_store(
    store: &ForgeStore,
    request: GetAttachment,
) -> Result<AttachmentTextPreview, CoreError> {
    let (attachment, file) = open_stored_attachment(store, request)?;
    let mut buf = Vec::new();
    file.take((ATTACHMENT_TEXT_PREVIEW_MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|_| missing_file_error(&attachment.name))?;
    let truncated = buf.len() > ATTACHMENT_TEXT_PREVIEW_MAX_BYTES;
    if truncated {
        buf.truncate(ATTACHMENT_TEXT_PREVIEW_MAX_BYTES);
    }
    let content = String::from_utf8_lossy(&buf).into_owned();
    Ok(AttachmentTextPreview { content, truncated })
}

#[tauri::command]
pub(crate) async fn list_attachments(
    state: State<'_, AppState>,
    request: ListAttachments,
) -> Result<Vec<Attachment>, CoreError> {
    let store = state.store.clone();
    run_blocking(move || store.list_attachments(request)).await
}

#[tauri::command]
pub(crate) async fn add_attachments(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AddAttachments,
) -> Result<Vec<AddAttachmentOutcome>, CoreError> {
    let store = state.store.clone();
    let (outcomes, any_committed) = run_blocking(move || Ok(add_attachments_in_store(&store, request))).await?;
    emit_committed(&app, any_committed);
    Ok(outcomes)
}

#[tauri::command]
pub(crate) async fn remove_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: RemoveAttachment,
) -> Result<AttachmentMutation, CoreError> {
    let store = state.store.clone();
    let result = run_blocking(move || store.remove_attachment(request)).await?;
    emit_committed(&app, result.changed && !result.replayed);
    Ok(result)
}

#[tauri::command]
pub(crate) async fn pick_attachment_files(window: tauri::WebviewWindow) -> Result<Vec<String>, String> {
    let (send, mut receive) = tauri::async_runtime::channel(1);
    window
        .clone()
        .run_on_main_thread(move || {
            let dialog = rfd::AsyncFileDialog::new()
                .set_title("Attach files")
                .set_parent(&window);
            let _ = send.try_send(dialog.pick_files());
        })
        .map_err(|error| error.to_string())?;
    let selection = receive.recv().await.ok_or("File picker did not open.")?;
    let Some(files) = selection.await else {
        return Ok(Vec::new());
    };
    files
        .into_iter()
        .map(|file| {
            file.path()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| "Attachment path is not valid UTF-8.".to_string())
        })
        .collect()
}

#[tauri::command]
pub(crate) async fn check_attachment_file(state: State<'_, AppState>, request: GetAttachment) -> Result<(), CoreError> {
    let store = state.store.clone();
    run_blocking(move || check_attachment_file_in_store(&store, request)).await
}

#[tauri::command]
pub(crate) async fn read_attachment_text(
    state: State<'_, AppState>,
    request: GetAttachment,
) -> Result<AttachmentTextPreview, CoreError> {
    let store = state.store.clone();
    run_blocking(move || read_attachment_text_in_store(&store, request)).await
}

#[tauri::command]
pub(crate) async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: GetAttachment,
) -> Result<(), CoreError> {
    let store = state.store.clone();
    run_blocking(move || {
        let path = resolve_stored_attachment_path(&store, request)?;
        app.opener()
            .open_path(path.to_string_lossy().as_ref(), None::<&str>)
            .map_err(|error| CoreError {
                code: ErrorCode::Storage,
                message: format!("The attachment could not be opened in its default application: {error}"),
                details: json!({}),
                retryable: false,
            })
    })
    .await
}

#[tauri::command]
pub(crate) async fn reveal_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: GetAttachment,
) -> Result<(), CoreError> {
    let store = state.store.clone();
    run_blocking(move || {
        let path = resolve_stored_attachment_path(&store, request)?;
        app.opener().reveal_item_in_dir(&path).map_err(|error| CoreError {
            code: ErrorCode::Storage,
            message: format!("The attachment could not be revealed in Finder: {error}"),
            details: json!({}),
            retryable: false,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remove_readonly_file(path: &str) {
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            perms.set_mode(0o600);
        }
        std::fs::set_permissions(path, perms).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn desktop_add_attachments_handles_each_file_independently_and_tracks_commits() {
        let directory = tempfile::tempdir().unwrap();
        let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
        store
            .create_project(forge_core::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap();
        store
            .create_ticket(forge_core::CreateTicket {
                request_key: "ticket".into(),
                project_prefix: "AT".into(),
                title: "Attach files".into(),
                stage: Some(forge_core::Stage::Todo),
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap();

        let good_file = directory.path().join("report.txt");
        std::fs::write(&good_file, b"hello attachment").unwrap();
        let folder = directory.path().join("screenshots");
        std::fs::create_dir(&folder).unwrap();
        let missing_file = directory.path().join("missing.png");

        let (outcomes, committed) = add_attachments_in_store(
            &store,
            AddAttachments {
                ticket_ref: "AT-1".into(),
                items: vec![
                    AddAttachmentItem {
                        request_key: "add-1".into(),
                        source_path: missing_file.to_string_lossy().into_owned(),
                    },
                    AddAttachmentItem {
                        request_key: "add-2".into(),
                        source_path: good_file.to_string_lossy().into_owned(),
                    },
                    AddAttachmentItem {
                        request_key: "add-3".into(),
                        source_path: folder.to_string_lossy().into_owned(),
                    },
                ],
            },
        );

        assert!(committed);
        assert_eq!(outcomes.len(), 3);
        assert!(matches!(
            &outcomes[0],
            AddAttachmentOutcome::Failed { file_name, code, .. }
            if file_name == "missing.png" && *code == ErrorCode::NotFound
        ));
        assert!(matches!(
            &outcomes[1],
            AddAttachmentOutcome::Added { file_name, attachment, .. }
            if file_name == "report.txt" && attachment.name == "report.txt" && attachment.size_bytes == 16
        ));
        assert!(matches!(
            &outcomes[2],
            AddAttachmentOutcome::Failed { file_name, message, .. }
            if file_name == "screenshots" && message.contains("Zip")
        ));

        let listed = store
            .list_attachments(ListAttachments {
                ticket_ref: "AT-1".into(),
                include_trash: false,
            })
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "report.txt");

        let (failed_only, committed_failed) = add_attachments_in_store(
            &store,
            AddAttachments {
                ticket_ref: "AT-1".into(),
                items: vec![AddAttachmentItem {
                    request_key: "add-4".into(),
                    source_path: missing_file.to_string_lossy().into_owned(),
                }],
            },
        );
        assert_eq!(failed_only.len(), 1);
        assert!(!committed_failed);

        let (replayed, committed_replay) = add_attachments_in_store(
            &store,
            AddAttachments {
                ticket_ref: "AT-1".into(),
                items: vec![AddAttachmentItem {
                    request_key: "add-2".into(),
                    source_path: good_file.to_string_lossy().into_owned(),
                }],
            },
        );
        assert_eq!(replayed.len(), 1);
        assert!(!committed_replay);
    }

    #[test]
    fn tauri_config_enables_scoped_asset_protocol_and_tight_csp() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let security = &config["app"]["security"];
        assert_eq!(security["assetProtocol"]["enable"], json!(true));
        assert_eq!(security["assetProtocol"]["scope"], json!([]));

        let csp = security["csp"].as_str().expect("csp string");
        assert!(csp.contains("default-src 'self'"), "csp: {csp}");
        assert!(
            csp.contains("img-src 'self' asset: http://asset.localhost"),
            "csp: {csp}"
        );
        assert!(
            csp.contains("media-src 'self' asset: http://asset.localhost"),
            "csp: {csp}"
        );
        assert!(
            csp.contains("frame-src 'self' asset: http://asset.localhost"),
            "csp: {csp}"
        );
        assert!(!csp.contains("script-src"), "csp should not loosen script-src: {csp}");
        assert!(!csp.contains("object-src"), "csp should not loosen object-src: {csp}");
        assert!(!csp.contains("unsafe-eval"), "csp should not allow unsafe-eval: {csp}");
    }

    #[test]
    fn asset_protocol_scope_allows_only_attachments_directory() {
        let directory = tempfile::tempdir().unwrap();
        let data_dir = directory.path();
        let db_path = data_dir.join("forge.sqlite3");
        let settings_path = data_dir.join("native-runtime.json");
        std::fs::write(&db_path, b"sqlite").unwrap();
        std::fs::write(&settings_path, b"{}").unwrap();

        let attachments_dir = prepare_attachments_dir(data_dir).unwrap();
        assert!(attachments_dir.is_dir());

        let stored_file = attachments_dir.join("att-1.svg");
        std::fs::write(&stored_file, b"<svg/>").unwrap();

        use tauri::Manager;
        let app = tauri::test::mock_app();
        let scope = app.asset_protocol_scope();
        scope_asset_protocol(&scope, &attachments_dir).unwrap();

        assert!(scope.is_allowed(&stored_file));
        assert!(!scope.is_allowed(&db_path));
        assert!(!scope.is_allowed(&settings_path));
        assert!(!scope.is_allowed(attachments_dir.join("..").join("forge.sqlite3")));
    }

    #[test]
    fn desktop_resolve_and_check_stored_attachment_validate_ticket_and_disk_file() {
        let directory = tempfile::tempdir().unwrap();
        let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
        store
            .create_project(forge_core::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap();
        let ticket = store
            .create_ticket(forge_core::CreateTicket {
                request_key: "ticket".into(),
                project_prefix: "AT".into(),
                title: "Open attachment".into(),
                stage: Some(forge_core::Stage::Todo),
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap()
            .ticket;

        let source = directory.path().join("diagram.pdf");
        std::fs::write(&source, b"%PDF-1.7").unwrap();
        let added = store
            .add_attachment(AddAttachment {
                request_key: "add-1".into(),
                ticket_ref: "AT-1".into(),
                source_path: source.to_string_lossy().into_owned(),
            })
            .unwrap()
            .attachment;

        let resolved = resolve_stored_attachment_path(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "diagram.pdf".into(),
                include_trash: false,
            },
        )
        .unwrap();
        assert_eq!(resolved, PathBuf::from(&added.stored_path));
        check_attachment_file_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "diagram.pdf".into(),
                include_trash: false,
            },
        )
        .unwrap();

        // Trash the ticket: hidden when include_trash is false, allowed when include_trash is true.
        let preview = store.preview_trash_ticket("AT-1", &ticket.revision).unwrap();
        store
            .trash_ticket(forge_core::TrashTicket {
                request_key: Some("trash-1".into()),
                reference: "AT-1".into(),
                expected_revision: ticket.revision,
                expected_scope: Some(preview.scope),
            })
            .unwrap();
        let hidden_err = resolve_stored_attachment_path(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "diagram.pdf".into(),
                include_trash: false,
            },
        )
        .unwrap_err();
        assert_eq!(hidden_err.code, ErrorCode::NotFound);
        assert!(
            hidden_err.message.contains("not found"),
            "unexpected error: {}",
            hidden_err.message
        );

        let trashed_resolved = resolve_stored_attachment_path(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "diagram.pdf".into(),
                include_trash: true,
            },
        )
        .unwrap();
        assert_eq!(trashed_resolved, PathBuf::from(&added.stored_path));

        // Remove the stored file on disk while keeping the DB row: returns a CoreError with a clear message.
        remove_readonly_file(&added.stored_path);

        let missing_err = check_attachment_file_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "diagram.pdf".into(),
                include_trash: true,
            },
        )
        .unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::NotFound);
        assert!(
            missing_err.message.contains("missing") || missing_err.message.contains("unreadable"),
            "unexpected error: {}",
            missing_err.message
        );
    }

    #[test]
    #[expect(clippy::too_many_lines)]
    fn desktop_read_attachment_text_respects_1mb_limit_utf8_boundaries_trash_and_missing_files() {
        const ONE_MIB: usize = 1024 * 1024;
        let directory = tempfile::tempdir().unwrap();
        let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
        store
            .create_project(forge_core::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap();
        let ticket = store
            .create_ticket(forge_core::CreateTicket {
                request_key: "ticket".into(),
                project_prefix: "AT".into(),
                title: "Read text attachments".into(),
                stage: Some(forge_core::Stage::Todo),
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap()
            .ticket;

        let add_bytes = |name: &str, key: &str, bytes: &[u8]| {
            let source = directory.path().join(name);
            std::fs::write(&source, bytes).unwrap();
            store
                .add_attachment(AddAttachment {
                    request_key: key.into(),
                    ticket_ref: "AT-1".into(),
                    source_path: source.to_string_lossy().into_owned(),
                })
                .unwrap()
                .attachment
        };

        // 1. Exact 1 MiB file -> not truncated.
        let exact_bytes = vec![b'x'; ONE_MIB];
        add_bytes("exact.log", "add-exact", &exact_bytes);
        let exact = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "exact.log".into(),
                include_trash: false,
            },
        )
        .unwrap();
        assert!(!exact.truncated);
        assert_eq!(exact.content.len(), ONE_MIB);

        // 2. > 1 MiB file -> truncated at 1 MiB.
        let mut over_bytes = vec![b'a'; ONE_MIB];
        over_bytes.extend_from_slice(b"tail-beyond-limit");
        add_bytes("huge.log", "add-huge", &over_bytes);
        let huge = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "huge.log".into(),
                include_trash: false,
            },
        )
        .unwrap();
        assert!(huge.truncated);
        assert_eq!(huge.content.len(), ONE_MIB);
        assert!(!huge.content.contains("tail-beyond-limit"));

        // 3. Invalid UTF-8 bytes -> replaced with U+FFFD rather than failing.
        add_bytes("bad-utf8.txt", "add-invalid", b"hello \xff\xfe world");
        let invalid = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "bad-utf8.txt".into(),
                include_trash: false,
            },
        )
        .unwrap();
        assert!(!invalid.truncated);
        assert!(invalid.content.starts_with("hello "));
        assert!(invalid.content.ends_with(" world"));
        assert!(invalid.content.contains('\u{FFFD}'));

        // 4. Multi-byte UTF-8 character split right across the 1 MiB boundary -> replaced with U+FFFD.
        let mut split_bytes = vec![b'b'; ONE_MIB - 2];
        split_bytes.extend_from_slice("🦀".as_bytes()); // 4 bytes: 2 inside 1 MiB, 2 beyond.
        add_bytes("split-utf8.txt", "add-split", &split_bytes);
        let split = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "split-utf8.txt".into(),
                include_trash: false,
            },
        )
        .unwrap();
        assert!(split.truncated);
        assert!(split.content.ends_with('\u{FFFD}'));
        assert_eq!(split.content.chars().count(), ONE_MIB - 1);

        // 5. Trashed ticket requires include_trash: true.
        let preview = store.preview_trash_ticket("AT-1", &ticket.revision).unwrap();
        store
            .trash_ticket(forge_core::TrashTicket {
                request_key: Some("trash-1".into()),
                reference: "AT-1".into(),
                expected_revision: ticket.revision,
                expected_scope: Some(preview.scope),
            })
            .unwrap();
        let hidden_err = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "bad-utf8.txt".into(),
                include_trash: false,
            },
        )
        .unwrap_err();
        assert_eq!(hidden_err.code, ErrorCode::NotFound);
        assert!(
            hidden_err.message.contains("not found"),
            "unexpected error: {}",
            hidden_err.message
        );

        let trashed_ok = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "bad-utf8.txt".into(),
                include_trash: true,
            },
        )
        .unwrap();
        assert!(trashed_ok.content.contains("hello "));

        // 6. Missing stored file on disk -> clear missing/unreadable CoreError.
        let missing_att = store
            .get_attachment(GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "exact.log".into(),
                include_trash: true,
            })
            .unwrap();
        remove_readonly_file(&missing_att.stored_path);

        let missing_err = read_attachment_text_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "exact.log".into(),
                include_trash: true,
            },
        )
        .unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::NotFound);
        assert!(
            missing_err.message.contains("missing") || missing_err.message.contains("unreadable"),
            "unexpected error: {}",
            missing_err.message
        );
    }

    #[test]
    fn desktop_check_attachment_file_rejects_fake_pdf_and_accepts_real_pdf() {
        let directory = tempfile::tempdir().unwrap();
        let store = ForgeStore::initialize(directory.path().join("forge.sqlite3")).unwrap();
        store
            .create_project(forge_core::CreateProject {
                request_key: "project".into(),
                name: "Atlas".into(),
                prefix: "AT".into(),
            })
            .unwrap();
        store
            .create_ticket(forge_core::CreateTicket {
                request_key: "ticket".into(),
                project_prefix: "AT".into(),
                title: "Check PDF header".into(),
                stage: Some(forge_core::Stage::Todo),
                description: None,
                parent_ref: None,
                label_ids: None,
            })
            .unwrap();

        let fake_pdf = directory.path().join("evil.pdf");
        std::fs::write(&fake_pdf, b"<html><script>alert(1)</script></html>").unwrap();
        store
            .add_attachment(AddAttachment {
                request_key: "add-fake".into(),
                ticket_ref: "AT-1".into(),
                source_path: fake_pdf.to_string_lossy().into_owned(),
            })
            .unwrap();

        let fake_err = check_attachment_file_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "evil.pdf".into(),
                include_trash: false,
            },
        )
        .unwrap_err();
        assert_eq!(fake_err.code, ErrorCode::InvalidInput);
        assert!(
            fake_err.message.contains("PDF"),
            "unexpected error: {}",
            fake_err.message
        );

        let short_pdf = directory.path().join("short.pdf");
        std::fs::write(&short_pdf, b"%PDF").unwrap();
        store
            .add_attachment(AddAttachment {
                request_key: "add-short".into(),
                ticket_ref: "AT-1".into(),
                source_path: short_pdf.to_string_lossy().into_owned(),
            })
            .unwrap();
        assert_eq!(
            check_attachment_file_in_store(
                &store,
                GetAttachment {
                    ticket_ref: "AT-1".into(),
                    name: "short.pdf".into(),
                    include_trash: false,
                },
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidInput
        );

        let real_pdf = directory.path().join("real.pdf");
        std::fs::write(&real_pdf, b"%PDF-1.7\n%body").unwrap();
        store
            .add_attachment(AddAttachment {
                request_key: "add-real".into(),
                ticket_ref: "AT-1".into(),
                source_path: real_pdf.to_string_lossy().into_owned(),
            })
            .unwrap();

        check_attachment_file_in_store(
            &store,
            GetAttachment {
                ticket_ref: "AT-1".into(),
                name: "real.pdf".into(),
                include_trash: false,
            },
        )
        .unwrap();
    }
}
