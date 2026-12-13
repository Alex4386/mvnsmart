//! Dialog boxes: template parsing, creation, DefDlgProcW and the dialog manager APIs.

pub mod create;
pub mod defdlg;
pub mod items;
pub mod template;

/// Built-in dialogs driven by Rust instead of a guest DLGPROC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalDlg {
    /// MessageBoxW: any WM_COMMAND ends the dialog with the command id.
    MessageBox,
}

#[derive(Clone, Debug, Default)]
pub struct DialogState {
    /// Dialog base units (pixels per 4 horizontal / 8 vertical dialog units).
    pub base: (i32, i32),
    /// Control that had the focus when the dialog was last deactivated.
    pub saved_focus: u32,
    /// DM_SETDEFID value (0 = none).
    pub def_id: u32,
    /// Font created from the template (deleted with the dialog).
    pub own_font: u32,
    pub internal: Option<InternalDlg>,
    /// EndDialog result, once called.
    pub ended: Option<u32>,
}
