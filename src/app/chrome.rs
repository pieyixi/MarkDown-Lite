//! 工具栏和查找条的命中区与绘制共用坐标，尺寸独立于阅读缩放。
use super::*;
pub(super) fn setting_icon(
    t: &ID2D1DCRenderTarget,
    b: &ID2D1SolidColorBrush,
    index: usize,
    x: f32,
    y: f32,
) {
    let line = |a, c, d, e| stroke(t, b, x + a, y + c, x + d, y + e);
    match index {
        0 => {
            unsafe {
                t.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: x + 8., Y: y },
                        radiusX: 4.,
                        radiusY: 4.,
                    },
                    b,
                    1.4,
                    None,
                );
            }
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                line(8. + 6. * c, 6. * s, 8. + 8.5 * c, 8.5 * s);
            }
        }
        1 => {
            unsafe {
                t.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x,
                            top: y - 6.,
                            right: x + 16.,
                            bottom: y + 6.,
                        },
                        radiusX: 2.,
                        radiusY: 2.,
                    },
                    b,
                    1.4,
                    None,
                );
            }
            line(0., -2., 16., -2.);
            line(6., -6., 6., -2.);
        }
        2 => {
            line(2., -7., 14., -7.);
            line(2., -7., 2., 7.);
            line(14., -7., 14., 7.);
            line(2., 7., 8., 3.);
            line(8., 3., 14., 7.);
        }
        _ => {
            line(0., -5., 16., -5.);
            line(0., 0., 15., 0.);
            line(15., 0., 15., 5.);
            line(15., 5., 8., 5.);
            line(8., 5., 11., 2.);
            line(8., 5., 11., 8.);
        }
    }
}
pub(super) fn step_rect(panel: D2D_RECT_F, next: bool) -> D2D_RECT_F {
    air::rect(
        panel.right - if next { 32. } else { 66. },
        panel.bottom + 4.,
        32.,
        32.,
    )
}
fn stroke(t: &ID2D1DCRenderTarget, b: &ID2D1SolidColorBrush, x: f32, y: f32, u: f32, v: f32) {
    unsafe {
        t.DrawLine(Vector2 { X: x, Y: y }, Vector2 { X: u, Y: v }, b, 1.4, None);
    }
}
pub(super) fn document_icon(
    t: &ID2D1DCRenderTarget,
    b: &ID2D1SolidColorBrush,
    x: f32,
    y: f32,
    editing: bool,
) {
    let scale: f32 = if editing { 1.23 } else { 1.11 };
    let line = |a, c, d, e| {
        stroke(
            t,
            b,
            x + a * scale,
            y + c * scale,
            x + d * scale,
            y + e * scale,
        )
    };
    if editing {
        line(1., 11., 10., 2.);
        line(10., 2., 13., 5.);
        line(13., 5., 4., 14.);
        line(4., 14., 0., 15.);
        line(0., 15., 1., 11.);
        line(8., 4., 11., 7.);
    } else {
        line(1., 1., 8., 1.);
        line(8., 1., 13., 6.);
        line(13., 6., 13., 15.);
        line(13., 15., 1., 15.);
        line(1., 15., 1., 1.);
        line(8., 1., 8., 6.);
        line(8., 6., 13., 6.);
    }
}
pub(super) fn shadow(
    t: &ID2D1DCRenderTarget,
    r: D2D_RECT_F,
    radius: f32,
    opacity: f32,
) -> Result<()> {
    for i in [6., 4., 2., 1.] {
        let ink = brush_with_alpha(t, 0x102843, 0.03 * opacity)?;
        unsafe {
            t.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: r.left - i,
                        right: r.right + i,
                        top: r.top - i * 0.4,
                        bottom: r.bottom + i * 1.25,
                    },
                    radiusX: radius + i,
                    radiusY: radius + i,
                },
                &ink,
            );
        }
    }
    Ok(())
}
impl AppState {
    pub(super) fn has_outline(&self) -> bool {
        (self.editing && !self.documents.is_empty())
            || self
                .documents
                .get(self.active)
                .is_some_and(|d| !d.toc.is_empty())
    }
    pub(super) fn feedback(
        &self,
        t: &ID2D1DCRenderTarget,
        r: D2D_RECT_F,
        id: ControlId,
        selected: bool,
    ) -> Result<()> {
        let alpha = if self.interaction.pressed == Some(id) {
            0.21
        } else {
            self.control_hover_amount(id) * 0.09
                + self.control_feedback_amount(id) * 0.08
                + if selected { 0.12 } else { 0. }
        };
        if alpha > 0. {
            let fill = brush_with_alpha(t, Palette::for_dark(self.dark).accent, alpha)?;
            unsafe {
                t.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: 7.,
                        radiusY: 7.,
                    },
                    &fill,
                );
            }
        }
        Ok(())
    }
    pub(super) fn draw_find_steps(
        &self,
        t: &ID2D1DCRenderTarget,
        panel: D2D_RECT_F,
        b: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        for next in [false, true] {
            let r = step_rect(panel, next);
            let y = r.top + 16.;
            self.feedback(t, r, ControlId::FindStep(next), false)?;
            let sign = if next { 1. } else { -1. };
            for dx in [-5., 5.] {
                stroke(
                    t,
                    b,
                    r.left + 16. + dx,
                    y + 1. - sign * 2.,
                    r.left + 16.,
                    y + 1. + sign * 3.,
                );
            }
        }
        Ok(())
    }
}
// Apply a default color without a selection edit.
pub(super) fn editor_theme(hwnd: HWND, dark: bool) {
    let _format = crate::editor::FormatGuard::begin(hwnd);
    let p = Palette::for_dark(dark);
    let bgr = |rgb: u32| rgb.swap_bytes() >> 8;
    // CHARFORMATW, cbSize, dwMask and crTextColor. Keep all other attributes.
    let mut cf = [0u32; 23];
    cf[0] = size_of_val(&cf) as u32;
    cf[1] = 0x40000000;
    cf[5] = bgr(p.text);
    unsafe {
        #[link(name = "uxtheme")]
        unsafe extern "system" {
            fn SetWindowTheme(hwnd: HWND, app: PCWSTR, ids: PCWSTR) -> i32;
        }
        let _ = SetWindowTheme(
            hwnd,
            if dark {
                w!("DarkMode_Explorer")
            } else {
                w!("Explorer")
            },
            PCWSTR::null(),
        );
        let modified = SendMessageW(hwnd, 0xB8, None, None);
        SendMessageW(hwnd, 0x400 + 67, None, Some(LPARAM(bgr(p.paper) as isize)));
        SendMessageW(hwnd, 0x400 + 68, None, Some(LPARAM(cf.as_ptr() as isize)));
        SendMessageW(
            hwnd,
            EDIT_SET_MODIFY,
            Some(WPARAM(modified.0 as usize)),
            None,
        );
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

// The shell may restore the last picker size after activation. Wait for its first idle.
pub(super) fn center_dialog(dlg: HWND) {
    unsafe {
        let mut class = [0u16; 32];
        let key = w!("MarkDown.Centered");
        if GetClassNameW(dlg, &mut class) == 6
            && class[..6] == [35, 51, 50, 55, 55, 48]
            && GetPropW(dlg, key).is_invalid()
            && let Ok(owner) = GetWindow(dlg, GW_OWNER)
        {
            let (mut a, mut d) = (RECT::default(), RECT::default());
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetWindowRect(owner, &mut a).is_ok()
                && GetWindowRect(dlg, &mut d).is_ok()
                && GetMonitorInfoW(
                    MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                )
                .as_bool()
            {
                let area = info.rcWork;
                let (width, height) = (d.right - d.left, d.bottom - d.top);
                let x = ((a.left + a.right - width) / 2)
                    .clamp(area.left, (area.right - width).max(area.left));
                let y = ((a.top + a.bottom - height) / 2)
                    .clamp(area.top, (area.bottom - height).max(area.top));
                let _ = SetPropW(dlg, key, Some(windows::Win32::Foundation::HANDLE(owner.0)));
                let _ = SetWindowPos(
                    dlg,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                );
            }
        }
    }
}
