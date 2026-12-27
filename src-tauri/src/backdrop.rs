//! The frosted layer behind a see-through window.
//!
//! Windows are always created transparent and the interface paints its own
//! background, so "see-through" is purely a matter of colours. Blurring what is
//! behind the window needs the compositor: on Windows a visual that samples the
//! desktop sits below the web view. Windows blurs that sample by a fixed
//! radius, so the strength is set by how opaque the layer is: at 1 only the
//! blurred picture shows, below that the sharp one mixes in.

use crate::error::Result;
use tauri::WebviewWindow;

/// Frost what is behind the window; 0 removes the layer. Does nothing where
/// the system offers no such effect.
pub fn set(window: &WebviewWindow, strength: f64) -> Result<()> {
    #[cfg(windows)]
    {
        let target = window.clone();
        window.run_on_main_thread(move || {
            // Decoration only: without it the window is still see-through.
            let _ = imp::set(&target, strength.clamp(0.0, 1.0) as f32);
        })?;
    }
    #[cfg(not(windows))]
    let _ = (window, strength);
    Ok(())
}

/// Let go of a closed window's layer. Call on the main thread.
pub fn forget(label: &str) {
    #[cfg(windows)]
    imp::forget(label);
    #[cfg(not(windows))]
    let _ = label;
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use tauri::WebviewWindow;
    use windows::core::{Interface, BOOL};
    use windows::System::DispatcherQueueController;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
    use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use windows::Win32::System::WinRT::{
        CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE,
        DQTYPE_THREAD_CURRENT,
    };
    use windows::UI::Composition::Desktop::DesktopWindowTarget;
    use windows::UI::Composition::{Compositor, SpriteVisual};
    use windows_numerics::Vector2;

    struct Layer {
        // Dropping the target takes the layer off the window.
        _target: DesktopWindowTarget,
        sprite: SpriteVisual,
    }

    #[derive(Default)]
    struct State {
        compositor: Option<Compositor>,
        // The compositor needs a dispatcher queue on its thread.
        _queue: Option<DispatcherQueueController>,
        layers: HashMap<String, Layer>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    pub fn forget(label: &str) {
        STATE.with_borrow_mut(|s| s.layers.remove(label));
    }

    pub fn set(
        window: &WebviewWindow,
        strength: f32,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        STATE.with_borrow_mut(|state| {
            if strength <= 0.0 {
                state.layers.remove(window.label());
                return Ok(());
            }
            if let Some(layer) = state.layers.get(window.label()) {
                layer.sprite.SetOpacity(strength)?;
                return Ok(());
            }
            if state.compositor.is_none() {
                if windows::System::DispatcherQueue::GetForCurrentThread().is_err() {
                    let options = DispatcherQueueOptions {
                        dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                        threadType: DQTYPE_THREAD_CURRENT,
                        apartmentType: DQTAT_COM_NONE,
                    };
                    state._queue = Some(unsafe { CreateDispatcherQueueController(options)? });
                }
                state.compositor = Some(Compositor::new()?);
            }
            let compositor = state.compositor.as_ref().unwrap();
            let hwnd = window.hwnd()?;
            let on = BOOL(1);
            let target = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    &on as *const BOOL as *const _,
                    std::mem::size_of::<BOOL>() as u32,
                )?;
                // Not topmost: the web view is drawn over it.
                compositor
                    .cast::<ICompositorDesktopInterop>()?
                    .CreateDesktopWindowTarget(hwnd, false)?
            };
            let sprite = compositor.CreateSpriteVisual()?;
            sprite.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            sprite.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
            sprite.SetOpacity(strength)?;
            target.SetRoot(&sprite)?;
            state.layers.insert(
                window.label().to_string(),
                Layer {
                    _target: target,
                    sprite,
                },
            );
            Ok(())
        })
    }
}
