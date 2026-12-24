//! Opening and closing the editor, and the slow work it asks for.

use std::{path::PathBuf, sync::Arc};

use codec::Metadata;
use document::{Document, LayerContent};
use pixels::{PixelBuffer, Rgba8, Size};

use super::App;
use crate::language::tr;
use crate::tf;
use crate::{
    editor::{Close, Editor, EditorAction, EditorSource},
    files,
    loader::AppEvent,
};

impl App {
    pub(super) fn edit_shown(&mut self, removes_background: bool) {
        let Some(shown) = &self.shown else { return };
        let (path, change) = (shown.path.clone(), shown.change());
        let pasted = shown.image.pixels.clone();
        self.loader.run_file_job(move || {
            Some(files::open_in_editor(
                &path,
                change,
                pasted,
                removes_background,
            ))
        });
    }

    pub(super) fn create_canvas(&mut self, size: Size, transparent: bool) {
        let mut document = Document::new(size);
        if !transparent {
            let Ok(white) = PixelBuffer::filled(size, Rgba8([255; 4])) else {
                self.notify(tr("This canvas is too large").into());
                return;
            };
            document.add_layer(tr("Background"), LayerContent::Image(Arc::new(white)));
        }
        self.start_editor(EditorSource {
            name: tr("Untitled").into(),
            document,
            project_path: None,
            metadata: Metadata::default(),
            removes_background: false,
        });
    }

    pub(super) fn start_editor(&mut self, source: EditorSource) {
        let Some(gpu) = &self.gpu else {
            self.waiting_project = Some(source);
            return;
        };
        if self.has_unsaved_changes() {
            self.notify(tr("Save or close the current project first").into());
            return;
        }
        self.editor_session += 1;
        let (session, proxy) = (self.editor_session, self.proxy.clone());
        let report = move |event| {
            // Fails only while the app is closing.
            let _ = proxy.send_event(AppEvent::Editor { session, event });
        };
        match Editor::new(
            source,
            &self.library.settings.editor,
            Arc::clone(&gpu.renderer),
            report,
        ) {
            Ok(editor) => {
                self.editor = Some(editor);
                self.pointer.dragging = false;
                self.slideshow = None;
                self.set_fullscreen(false);
                self.update_title();
            }
            Err(error) => self.notify(tf!("Can't start the editor: {error}", error = error)),
        }
    }

    /// In the editor, images become new layers.
    pub(super) fn open_or_add(&mut self, path: PathBuf) {
        if self.editor.is_some() && !files::is_project(&path) {
            self.loader
                .run_file_job(move || Some(files::open_layer(&path)));
        } else {
            self.open(path);
        }
    }

    pub(super) fn add_to_editor(&mut self, name: &str, image: Arc<PixelBuffer>) {
        if let Some(editor) = &mut self.editor {
            editor.add_image(name, image);
        }
    }

    pub(super) fn run_editor_action(&mut self, action: EditorAction) {
        let Some(editor) = &self.editor else { return };
        match action {
            EditorAction::Close(close) => self.close_editor(close),
            EditorAction::Run(command) => self.run(command),
            EditorAction::AddImages => self.loader.run_file_job(files::pick),
            EditorAction::PickBackground(layer) => {
                let session = self.editor_session;
                self.loader
                    .run_file_job(move || files::pick_background(session, layer));
            }
            EditorAction::Paste => self.loader.run_file_job(|| Some(files::paste())),
            EditorAction::Copy(document) => self
                .loader
                .run_file_job(move || Some(files::copy_document(&document))),
            EditorAction::Merge(document, ids) => self
                .loader
                .run_file_job(move || Some(files::merge(document, ids))),
            EditorAction::SaveProject { choose_path, close } => {
                let known = editor.project_path.clone().filter(|_| !choose_path);
                let (name, document) = (editor.name.clone(), editor.document().clone());
                let session = self.editor_session;
                self.loader.run_file_job(move || {
                    files::save_project(session, known, &name, document, close)
                });
            }
            EditorAction::Export(settings) => {
                let (name, document) = (editor.name.clone(), editor.document().clone());
                let metadata = editor.metadata.clone();
                self.loader
                    .run_file_job(move || files::export(&name, &document, &metadata, settings));
            }
        }
    }

    pub(super) fn close_editor(&mut self, close: Close) {
        if let Some(editor) = self.editor.take() {
            let settings = editor.settings_to_save();
            self.change_settings(|current| current.editor = settings);
        }
        match close {
            Close::Editor => {}
            Close::App => self.quitting = true,
            Close::Open(path) => self.open(path),
        }
        self.update_title();
        self.request_redraw();
    }

    pub(super) fn on_project_saved(
        &mut self,
        session: u64,
        path: PathBuf,
        document: Document,
        close: Option<Close>,
    ) {
        let Some(editor) = self
            .editor
            .as_mut()
            .filter(|_| session == self.editor_session)
        else {
            return;
        };
        editor.name = files::stem(&path);
        editor.project_path = Some(path);
        editor.mark_saved(document);
        // Anything changed while saving isn't in the file yet.
        match close.filter(|_| !editor.has_unsaved_changes()) {
            Some(close) => self.close_editor(close),
            None => {
                self.notify(tr("Project saved").into());
                self.update_title();
            }
        }
    }
}
