//! Data types of USER state: classes, windows, messages, timers, modal frames. Data only.

use super::controls::ControlState;
use super::region::RectList;
use crate::gwes::{Point, Rect};
use crate::kernel::ThreadId;

/// A window procedure: a built-in Rust procedure or a guest (or foreign HLE) address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proc {
    Internal(InternalProc),
    Guest(u32),
}

/// Built-in window procedures. Each is registered under "gwes.internal" with the name from `name()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InternalProc {
    Def,
    Button,
    Static,
    Edit,
    ListBox,
    ComboBox,
    ComboLBox,
    ScrollBar,
    Dialog,
    Menu,
    CommandBar,
}

impl InternalProc {
    pub const ALL: [InternalProc; 11] = [
        InternalProc::Def,
        InternalProc::Button,
        InternalProc::Static,
        InternalProc::Edit,
        InternalProc::ListBox,
        InternalProc::ComboBox,
        InternalProc::ComboLBox,
        InternalProc::ScrollBar,
        InternalProc::Dialog,
        InternalProc::Menu,
        InternalProc::CommandBar,
    ];
    pub fn name(self) -> &'static str {
        match self {
            InternalProc::Def => "DefWindowProc",
            InternalProc::Button => "ButtonWndProc",
            InternalProc::Static => "StaticWndProc",
            InternalProc::Edit => "EditWndProc",
            InternalProc::ListBox => "ListBoxWndProc",
            InternalProc::ComboBox => "ComboBoxWndProc",
            InternalProc::ComboLBox => "ComboLBoxWndProc",
            InternalProc::ScrollBar => "ScrollBarWndProc",
            InternalProc::Dialog => "DialogWndProc",
            InternalProc::Menu => "MenuWndProc",
            InternalProc::CommandBar => "CommandBarWndProc",
        }
    }
}

pub const INTERNAL_DLL: &str = "gwes.internal";

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub atom: u32,
    pub style: u32,
    pub proc_: Proc,
    pub cls_extra: Vec<u8>,
    pub wnd_extra: u32,
    pub hinstance: u32,
    pub icon: u32,
    pub cursor: u32,
    pub brush: u32,
    /// Guest pointer (or resource id) of lpszMenuName, as registered.
    pub menu_name: u32,
    pub builtin: bool,
}

/// Scroll bar state (window scroll bars and SCROLLBAR controls).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollInfo {
    pub min: i32,
    pub max: i32,
    pub page: u32,
    pub pos: i32,
    pub track: i32,
}

impl ScrollInfo {
    /// Highest valid position (max - page + 1 when a page is set).
    pub fn max_pos(&self) -> i32 {
        if self.page > 0 { (self.max - self.page as i32 + 1).max(self.min) } else { self.max }
    }
    pub fn clamp(&self, p: i32) -> i32 {
        p.clamp(self.min.min(self.max_pos()), self.max_pos().max(self.min))
    }
}

#[derive(Debug)]
pub struct Window {
    pub hwnd: u32,
    pub class: usize,
    pub style: u32,
    pub ex_style: u32,
    /// Control id (child) or menu handle (top-level).
    pub id: u32,
    /// Parent window for WS_CHILD windows, 0 for top-level windows.
    pub parent: u32,
    pub owner: u32,
    /// Children in z-order, topmost first.
    pub children: Vec<u32>,
    /// Window rectangle relative to the parent's client origin (screen for top-level windows).
    pub rect: Rect,
    pub text: String,
    pub proc_: Proc,
    pub extra: Vec<u8>,
    pub userdata: u32,
    pub tid: ThreadId,
    pub hinstance: u32,
    /// Pending update region in client coordinates.
    pub update: RectList,
    pub erase: bool,
    /// Non-client area needs drawing.
    pub nc_dirty: bool,
    /// WM_SETREDRAW(FALSE) state.
    pub no_redraw: bool,
    pub destroying: bool,
    pub font: u32,
    pub vscroll: ScrollInfo,
    pub hscroll: ScrollInfo,
    /// HDC handed out by BeginPaint (0 when not painting).
    pub paint_dc: u32,
    /// Built-in control or dialog state.
    pub ctl: ControlState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    pub hwnd: u32,
    pub msg: u32,
    pub wparam: u32,
    pub lparam: u32,
    pub time: u32,
    pub pt: Point,
}

/// A message sent from another thread, waiting for the receiver.
#[derive(Clone, Copy, Debug)]
pub struct SentMsg {
    pub id: u32,
    pub msg: Msg,
}

#[derive(Default, Debug)]
pub struct Queue {
    pub posted: std::collections::VecDeque<Msg>,
    pub input: std::collections::VecDeque<Msg>,
    pub sent: std::collections::VecDeque<SentMsg>,
    /// PostQuitMessage exit code.
    pub quit: Option<u32>,
    /// The last message retrieved (GetMessagePos / GetMessageTime).
    pub last: Msg,
}

#[derive(Clone, Copy, Debug)]
pub struct Timer {
    pub hwnd: u32,
    pub id: u32,
    pub elapse: u32,
    pub due: f64,
    pub proc_: u32,
    pub tid: ThreadId,
    /// Due and waiting to be retrieved as WM_TIMER.
    pub ready: bool,
}

/// A nested modal loop (MessageBoxW, DialogBoxIndirectParamW, TrackPopupMenuEx) running on a thread.
#[derive(Clone, Copy, Debug)]
pub struct ModalFrame {
    pub hwnd: u32,
    pub kind: ModalKind,
    pub result: Option<u32>,
    /// Owner window disabled for the duration of the loop (re-enabled at the end).
    pub disabled_owner: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    Dialog,
    MessageBox,
    Menu,
}

/// Pointer tracking of a non-client element (window scroll bar or caption button).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NcTrack {
    pub hwnd: u32,
    pub hit: i32,
    /// SB_* code being auto-repeated or the thumb offset for drags.
    pub code: u32,
    pub grab: i32,
}

/// Last left-button press (double-click detection).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClickInfo {
    pub hwnd: u32,
    pub time: f64,
    pub pt: Point,
}
