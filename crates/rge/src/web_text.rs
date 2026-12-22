//! Text input in the browser through a hidden `<input>`, like Godot's web
//! export does. A canvas cannot open a phone's on-screen keyboard, and its key
//! events miss text from input methods, dead keys and soft keyboards; a real
//! input element gets all of them. While a `LineEdit` or `TextEdit` is being
//! edited the hidden input has the focus, and what is typed into it is passed
//! on as [`TextEvent`]s. Copy, cut and paste use the browser's clipboard events,
//! the only synchronous way to reach the clipboard from a page.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::TextEvent;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

pub(crate) struct WebText {
    input: web_sys::HtmlInputElement,
    queue: Rc<RefCell<Vec<TextEvent>>>,
    /// The selected text, for copy and cut events.
    selection: Rc<RefCell<String>>,
    active: bool,
    _listeners: Vec<Closure<dyn FnMut(web_sys::Event)>>,
}

impl WebText {
    pub(crate) fn new() -> Option<Self> {
        let document = web_sys::window()?.document()?;
        let input: web_sys::HtmlInputElement =
            document.create_element("input").ok()?.dyn_into().ok()?;
        input.set_type("text");
        for (name, value) in [
            ("autocomplete", "off"),
            ("autocapitalize", "off"),
            ("autocorrect", "off"),
            ("spellcheck", "false"),
            ("aria-hidden", "true"),
            ("tabindex", "-1"),
        ] {
            input.set_attribute(name, value).ok()?;
        }
        // Invisible but focusable. 16px text stops iOS from zooming the page.
        input
            .set_attribute(
                "style",
                "position:fixed;left:0;bottom:0;width:1px;height:1px;opacity:0;border:0;\
                 padding:0;margin:0;font-size:16px;pointer-events:none;",
            )
            .ok()?;
        document.body()?.append_child(&input).ok()?;

        let queue: Rc<RefCell<Vec<TextEvent>>> = Rc::default();
        let mut listeners = Vec::new();
        let mut listen = |event: &str, f: Box<dyn FnMut(web_sys::Event)>| -> Option<()> {
            let closure = Closure::wrap(f);
            input
                .add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())
                .ok()?;
            listeners.push(closure);
            Some(())
        };

        // Editing keys arrive as keydown; their default action is stopped so
        // they don't also show up as input events.
        let q = queue.clone();
        listen(
            "keydown",
            Box::new(move |e: web_sys::Event| {
                let Some(e) = e.dyn_ref::<web_sys::KeyboardEvent>() else {
                    return;
                };
                // Cmd on macOS, Ctrl elsewhere; Option / Ctrl jump words.
                let mac = web_sys::window()
                    .and_then(|w| w.navigator().platform().ok())
                    .is_some_and(|p| p.starts_with("Mac"));
                // Keys that pick or confirm an input method's candidate are
                // not for the text. Safari sends the confirming Enter after
                // the composition, told apart only by the old key code 229.
                // (Android sends that code for ordinary keys as well.)
                if e.is_composing() || (mac && e.key_code() == 229) {
                    if e.key() == "Tab" {
                        // Else the browser would focus something else.
                        e.prevent_default();
                    }
                    return;
                }
                let (command, word) = if mac {
                    (e.meta_key(), e.alt_key())
                } else {
                    (e.ctrl_key(), e.ctrl_key())
                };
                let shift = e.shift_key();
                let event = match e.key().as_str() {
                    "Backspace" if word => TextEvent::DeleteWordLeft,
                    "Delete" if word => TextEvent::DeleteWordRight,
                    "Backspace" => TextEvent::Backspace,
                    "Delete" => TextEvent::Delete,
                    // Cmd+arrow goes to the ends of a line or of the text on macOS.
                    "ArrowLeft" if mac && command && shift => TextEvent::SelectHome,
                    "ArrowRight" if mac && command && shift => TextEvent::SelectEnd,
                    "ArrowLeft" if mac && command => TextEvent::Home,
                    "ArrowRight" if mac && command => TextEvent::End,
                    "ArrowUp" if mac && command && shift => TextEvent::SelectDocumentStart,
                    "ArrowDown" if mac && command && shift => TextEvent::SelectDocumentEnd,
                    "ArrowUp" if mac && command => TextEvent::DocumentStart,
                    "ArrowDown" if mac && command => TextEvent::DocumentEnd,
                    "ArrowUp" if shift => TextEvent::SelectUp,
                    "ArrowDown" if shift => TextEvent::SelectDown,
                    "ArrowUp" => TextEvent::Up,
                    "ArrowDown" => TextEvent::Down,
                    "PageUp" if shift => TextEvent::SelectPageUp,
                    "PageDown" if shift => TextEvent::SelectPageDown,
                    "PageUp" => TextEvent::PageUp,
                    "PageDown" => TextEvent::PageDown,
                    // Taken here, or the browser would focus something else.
                    "Tab" if !(shift || e.ctrl_key() || e.alt_key() || e.meta_key()) => {
                        TextEvent::Tab
                    }
                    "ArrowLeft" => match (shift, word) {
                        (false, false) => TextEvent::Left,
                        (true, false) => TextEvent::SelectLeft,
                        (false, true) => TextEvent::WordLeft,
                        (true, true) => TextEvent::SelectWordLeft,
                    },
                    "ArrowRight" => match (shift, word) {
                        (false, false) => TextEvent::Right,
                        (true, false) => TextEvent::SelectRight,
                        (false, true) => TextEvent::WordRight,
                        (true, true) => TextEvent::SelectWordRight,
                    },
                    "Home" if command && shift => TextEvent::SelectDocumentStart,
                    "End" if command && shift => TextEvent::SelectDocumentEnd,
                    "Home" if command => TextEvent::DocumentStart,
                    "End" if command => TextEvent::DocumentEnd,
                    "Home" if shift => TextEvent::SelectHome,
                    "End" if shift => TextEvent::SelectEnd,
                    "Home" => TextEvent::Home,
                    "End" => TextEvent::End,
                    "Enter" => TextEvent::Enter,
                    "Escape" => TextEvent::Escape,
                    "a" | "A" if command => TextEvent::SelectAll,
                    "z" | "Z" if command && shift => TextEvent::Redo,
                    "z" | "Z" if command => TextEvent::Undo,
                    "y" | "Y" if command => TextEvent::Redo,
                    // Copy, cut and paste come as clipboard events.
                    _ => return,
                };
                e.prevent_default();
                q.borrow_mut().push(event);
            }),
        )?;

        // Typed characters (and soft-keyboard deletes, whose keydown is
        // often "Unidentified").
        let q = queue.clone();
        let field = input.clone();
        listen(
            "input",
            Box::new(move |e: web_sys::Event| {
                let Some(e) = e.dyn_ref::<web_sys::InputEvent>() else {
                    return;
                };
                // Composed text (an input method, a word on a phone keyboard)
                // is taken whole at `compositionend`.
                if e.is_composing() || e.input_type() == "insertCompositionText" {
                    return;
                }
                let kind = e.input_type();
                if kind.starts_with("insert") {
                    if let Some(text) = e.data() {
                        q.borrow_mut().push(TextEvent::Text(text));
                    }
                } else if kind == "deleteContentBackward" {
                    q.borrow_mut().push(TextEvent::Backspace);
                } else if kind == "deleteContentForward" {
                    q.borrow_mut().push(TextEvent::Delete);
                }
                field.set_value("");
            }),
        )?;

        let q = queue.clone();
        let field = input.clone();
        listen(
            "compositionend",
            Box::new(move |e: web_sys::Event| {
                if let Some(text) = e
                    .dyn_ref::<web_sys::CompositionEvent>()
                    .and_then(|e| e.data())
                    .filter(|t| !t.is_empty())
                {
                    q.borrow_mut().push(TextEvent::Text(text));
                }
                field.set_value("");
            }),
        )?;

        // The browser asks what to copy; the selection is kept up to date.
        let selection: Rc<RefCell<String>> = Rc::default();
        for (name, cut) in [("copy", false), ("cut", true)] {
            let (q, sel) = (queue.clone(), selection.clone());
            listen(
                name,
                Box::new(move |e: web_sys::Event| {
                    let Some(e) = e.dyn_ref::<web_sys::ClipboardEvent>() else {
                        return;
                    };
                    let text = sel.borrow().clone();
                    if text.is_empty() {
                        return;
                    }
                    if let Some(data) = e.clipboard_data() {
                        let _ = data.set_data("text/plain", &text);
                    }
                    e.prevent_default();
                    q.borrow_mut()
                        .push(if cut { TextEvent::Cut } else { TextEvent::Copy });
                }),
            )?;
        }
        let q = queue.clone();
        listen(
            "paste",
            Box::new(move |e: web_sys::Event| {
                let Some(e) = e.dyn_ref::<web_sys::ClipboardEvent>() else {
                    return;
                };
                e.prevent_default();
                if let Some(text) = e
                    .clipboard_data()
                    .and_then(|d| d.get_data("text/plain").ok())
                    .filter(|t| !t.is_empty())
                {
                    q.borrow_mut().push(TextEvent::Paste(text));
                }
            }),
        )?;

        Some(Self {
            input,
            queue,
            selection,
            active: false,
            _listeners: listeners,
        })
    }

    /// Gives the hidden input the focus while text is being edited (opening
    /// the on-screen keyboard), and hands it back to the canvas afterwards.
    pub(crate) fn set_active(
        &mut self,
        editing: bool,
        canvas: Option<&web_sys::HtmlCanvasElement>,
    ) {
        let element: &web_sys::Element = self.input.as_ref();
        let focused = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.active_element())
            .is_some_and(|e| e == *element);
        if editing && !focused {
            // Also when a click on the canvas took the focus back.
            let _ = self.input.focus();
        } else if !editing && self.active {
            let _ = self.input.blur();
            if let Some(canvas) = canvas {
                let _ = canvas.focus();
            }
        }
        self.active = editing;
    }

    /// Read-only text needs the hidden input for its copy events, but no
    /// on-screen keyboard.
    pub(crate) fn set_keyboard_wanted(&self, wanted: bool) {
        let mode = if wanted { "text" } else { "none" };
        let input: &web_sys::Element = self.input.as_ref();
        if input.get_attribute("inputmode").as_deref() != Some(mode) {
            let _ = input.set_attribute("inputmode", mode);
        }
    }

    /// The text a copy or cut takes (the selection of what is being edited).
    pub(crate) fn set_selection(&self, text: String) {
        *self.selection.borrow_mut() = text;
    }

    /// Moves what was typed since the last frame into the engine's input.
    pub(crate) fn drain(&self, input: &mut rge_core::Input) {
        for event in self.queue.borrow_mut().drain(..) {
            input.push_text_event(event);
        }
    }
}
