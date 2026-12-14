//! API table registration for USER (coredll.dll, commctrl.dll) and the "gwes.internal" window procedures.

use super::types::INTERNAL_DLL;
use super::*;
use crate::api::{ApiFn, ApiTable};

const COREDLL: &str = "coredll.dll";
const COMMCTRL: &str = "commctrl.dll";

const COREDLL_APIS: &[(&str, ApiFn)] = &[
    // classes
    ("RegisterClassW", class::api_register_class),
    ("UnregisterClassW", class::api_unregister_class),
    ("GetClassInfoW", class::api_get_class_info),
    ("GetClassNameW", class::api_get_class_name),
    ("GetClassLongW", class::api_get_class_long),
    ("SetClassLongW", class::api_set_class_long),
    // windows
    ("CreateWindowExW", create::api_create_window_ex),
    ("DestroyWindow", create::api_destroy_window),
    ("DefWindowProcW", defproc::api_def_window_proc),
    ("CallWindowProcW", winapi::api_call_window_proc),
    ("GetParent", winapi::api_get_parent),
    ("SetParent", winpos::api_set_parent),
    ("GetWindow", winapi::api_get_window),
    ("IsChild", winapi::api_is_child),
    ("IsWindow", winapi::api_is_window),
    ("IsWindowVisible", winapi::api_is_window_visible),
    ("IsWindowEnabled", winapi::api_is_window_enabled),
    ("EnableWindow", winapi::api_enable_window),
    ("GetWindowLongW", winapi::api_get_window_long),
    ("SetWindowLongW", winapi::api_set_window_long),
    ("GetWindowTextW", winapi::api_get_window_text),
    ("GetWindowTextLengthW", winapi::api_get_window_text_length),
    ("SetWindowTextW", winapi::api_set_window_text),
    ("GetWindowRect", winapi::api_get_window_rect),
    ("GetClientRect", winapi::api_get_client_rect),
    ("MapWindowPoints", winapi::api_map_window_points),
    ("ClientToScreen", winapi::api_client_to_screen),
    ("ScreenToClient", winapi::api_screen_to_client),
    ("FindWindowW", winapi::api_find_window),
    ("WindowFromPoint", winapi::api_window_from_point),
    ("ChildWindowFromPoint", winapi::api_child_window_from_point),
    ("EnumWindows", winapi::api_enum_windows),
    ("GetDesktopWindow", winapi::api_get_desktop_window),
    ("SetWindowPos", winpos::api_set_window_pos),
    ("MoveWindow", winpos::api_move_window),
    ("ShowWindow", winpos::api_show_window),
    ("BringWindowToTop", winpos::api_bring_window_to_top),
    ("AdjustWindowRectEx", winpos::api_adjust_window_rect_ex),
    // focus / activation / capture
    ("GetActiveWindow", focus::api_get_active_window),
    ("SetActiveWindow", focus::api_set_active_window),
    ("GetForegroundWindow", focus::api_get_foreground_window),
    ("SetForegroundWindow", focus::api_set_foreground_window),
    ("GetFocus", focus::api_get_focus),
    ("SetFocus", focus::api_set_focus),
    ("GetCapture", focus::api_get_capture),
    ("SetCapture", focus::api_set_capture),
    ("ReleaseCapture", focus::api_release_capture),
    // messages
    ("GetMessageW", message::api_get_message),
    ("PeekMessageW", message::api_peek_message),
    ("PostMessageW", message::api_post_message),
    ("PostThreadMessageW", message::api_post_thread_message),
    ("PostQuitMessage", message::api_post_quit_message),
    ("SendMessageW", message::api_send_message),
    ("SendNotifyMessageW", message::api_send_notify_message),
    ("DispatchMessageW", message::api_dispatch_message),
    ("TranslateMessage", message::api_translate_message),
    ("GetMessagePos", message::api_get_message_pos),
    ("GetMessageQueueReadyTimeStamp", message::api_get_message_queue_ready_time_stamp),
    ("RegisterWindowMessageW", misc::api_register_window_message),
    // timers
    ("SetTimer", timer::api_set_timer),
    ("KillTimer", timer::api_kill_timer),
    // painting
    ("BeginPaint", paint::api_begin_paint),
    ("EndPaint", paint::api_end_paint),
    ("GetDC", paint::api_get_dc),
    ("GetWindowDC", paint::api_get_window_dc),
    ("ReleaseDC", paint::api_release_dc),
    ("InvalidateRect", paint::api_invalidate_rect),
    ("ValidateRect", paint::api_validate_rect),
    ("UpdateWindow", paint::api_update_window),
    ("GetUpdateRgn", paint::api_get_update_rgn),
    ("GetUpdateRect", paint::api_get_update_rect),
    ("RedrawWindow", paint::api_redraw_window),
    ("ScrollWindowEx", paint::api_scroll_window_ex),
    // input
    ("GetAsyncKeyState", input::api_get_async_key_state),
    ("GetKeyState", input::api_get_key_state),
    ("GetCursorPos", input::api_get_cursor_pos),
    ("SetCursorPos", input::api_set_cursor_pos),
    ("SetCursor", input::api_set_cursor),
    ("GetCursor", input::api_get_cursor),
    ("ShowCursor", input::api_show_cursor),
    ("ClipCursor", input::api_clip_cursor),
    ("LoadCursorW", input::api_load_cursor),
    ("keybd_event", input::api_keybd_event),
    ("mouse_event", input::api_mouse_event),
    // dialogs
    ("CreateDialogIndirectParamW", dialog::create::api_create_dialog_indirect_param),
    ("DialogBoxIndirectParamW", dialog::create::api_dialog_box_indirect_param),
    ("EndDialog", dialog::defdlg::api_end_dialog),
    ("DefDlgProcW", dialog::defdlg::api_def_dlg_proc),
    ("IsDialogMessageW", dialog::defdlg::api_is_dialog_message),
    ("GetDlgItem", dialog::items::api_get_dlg_item),
    ("GetDlgCtrlID", dialog::items::api_get_dlg_ctrl_id),
    ("GetDlgItemInt", dialog::items::api_get_dlg_item_int),
    ("SetDlgItemInt", dialog::items::api_set_dlg_item_int),
    ("GetDlgItemTextW", dialog::items::api_get_dlg_item_text),
    ("SetDlgItemTextW", dialog::items::api_set_dlg_item_text),
    ("SendDlgItemMessageW", dialog::items::api_send_dlg_item_message),
    ("GetNextDlgTabItem", dialog::items::api_get_next_dlg_tab_item),
    ("GetNextDlgGroupItem", dialog::items::api_get_next_dlg_group_item),
    ("CheckRadioButton", dialog::items::api_check_radio_button),
    ("MapDialogRect", dialog::items::api_map_dialog_rect),
    ("GetDialogBaseUnits", dialog::items::api_get_dialog_base_units),
    ("MessageBoxW", msgbox::api_message_box),
    // scroll bars
    ("SetScrollInfo", controls::scrollbar::api_set_scroll_info),
    ("GetScrollInfo", controls::scrollbar::api_get_scroll_info),
    ("SetScrollPos", controls::scrollbar::api_set_scroll_pos),
    ("SetScrollRange", controls::scrollbar::api_set_scroll_range),
    // menus
    ("LoadMenuW", menu::api::api_load_menu),
    ("CreateMenu", menu::api::api_create_menu),
    ("CreatePopupMenu", menu::api::api_create_popup_menu),
    ("DestroyMenu", menu::api::api_destroy_menu),
    ("AppendMenuW", menu::api::api_append_menu),
    ("InsertMenuW", menu::api::api_insert_menu),
    ("DeleteMenu", menu::api::api_delete_menu),
    ("RemoveMenu", menu::api::api_remove_menu),
    ("CheckMenuItem", menu::api::api_check_menu_item),
    ("EnableMenuItem", menu::api::api_enable_menu_item),
    ("GetSubMenu", menu::api::api_get_sub_menu),
    ("GetMenuItemInfoW", menu::api::api_get_menu_item_info),
    ("SetMenuItemInfoW", menu::api::api_set_menu_item_info),
    ("DrawMenuBar", menu::api::api_draw_menu_bar),
    ("TrackPopupMenuEx", menu::popup::api_track_popup_menu_ex),
    // resources
    ("LoadStringW", resource::api_load_string),
    ("LoadAcceleratorsW", resource::api_load_accelerators),
    ("TranslateAcceleratorW", resource::api_translate_accelerator),
    // clipboard, metrics, rectangles, common dialogs
    ("RegisterClipboardFormatW", misc::api_register_clipboard_format),
    ("GetClipboardFormatNameW", misc::api_get_clipboard_format_name),
    ("IsClipboardFormatAvailable", misc::api_is_clipboard_format_available),
    ("GetSystemMetrics", misc::api_get_system_metrics),
    ("SystemParametersInfoW", misc::api_system_parameters_info),
    ("CopyRect", misc::api_copy_rect),
    ("EqualRect", misc::api_equal_rect),
    ("InflateRect", misc::api_inflate_rect),
    ("IntersectRect", misc::api_intersect_rect),
    ("UnionRect", misc::api_union_rect),
    ("SubtractRect", misc::api_subtract_rect),
    ("IsRectEmpty", misc::api_is_rect_empty),
    ("OffsetRect", misc::api_offset_rect),
    ("PtInRect", misc::api_pt_in_rect),
    ("SetRect", misc::api_set_rect),
    ("SetRectEmpty", misc::api_set_rect_empty),
    ("GetOpenFileNameW", misc::api_get_file_name),
    ("GetSaveFileNameW", misc::api_get_file_name),
];

const COMMCTRL_APIS: &[(&str, ApiFn)] = &[
    ("CommandBar_Create", commctrl::api_command_bar_create),
    ("CommandBar_Show", commctrl::api_command_bar_show),
    ("CommandBar_Height", commctrl::api_command_bar_height),
    ("CommandBar_InsertMenubar", commctrl::api_command_bar_insert_menubar),
    ("CommandBar_InsertMenubarEx", commctrl::api_command_bar_insert_menubar_ex),
    ("CommandBar_GetMenu", commctrl::api_command_bar_get_menu),
    ("CommandBar_DrawMenuBar", commctrl::api_command_bar_draw_menu_bar),
    ("CommandBar_AddAdornments", commctrl::api_command_bar_add_adornments),
    ("CommandBar_AddBitmap", commctrl::api_command_bar_add_bitmap),
    ("CommandBar_InsertComboBox", commctrl::api_command_bar_insert_combo_box),
    ("CommandBar_GetItemWindow", commctrl::api_command_bar_get_item_window),
    ("IsCommandBarMessage", commctrl::api_is_command_bar_message),
    ("InitCommonControls", commctrl::api_init_common_controls),
    ("InitCommonControlsEx", commctrl::api_init_common_controls_ex),
    ("CreatePropertySheetPageW", commctrl::api_create_property_sheet_page),
    ("DestroyPropertySheetPage", commctrl::api_destroy_property_sheet_page),
    ("PropertySheetW", commctrl::api_property_sheet),
];

pub fn register(t: &mut ApiTable) {
    for &(name, f) in COREDLL_APIS {
        t.def(COREDLL, name, f);
    }
    for &(name, f) in COMMCTRL_APIS {
        t.def(COMMCTRL, name, f);
    }
    for (name, f) in wndproc::internal_exports() {
        t.def(INTERNAL_DLL, name, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_every_owned_api_once() {
        let mut t = ApiTable::default();
        register(&mut t);
        assert_eq!(COREDLL_APIS.len() + COMMCTRL_APIS.len() + types::InternalProc::ALL.len(), t.len());
        for n in ["CreateWindowExW", "LoadStringW", "MessageBoxW", "GetSystemMetrics", "TrackPopupMenuEx"] {
            assert!(t.get(COREDLL, n).is_some(), "{n}");
        }
        assert!(t.get(COMMCTRL, "CommandBar_InsertMenubarEx").is_some());
        assert!(t.get(INTERNAL_DLL, "ButtonWndProc").is_some());
    }
}
