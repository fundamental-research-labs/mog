/// Internal state tracking for element writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ElementState {
    /// Currently writing attributes (between `<tag` and `>`)
    InAttributes,
    /// Element's opening tag is complete (after `>`)
    InContent,
}

use super::XmlWriter;

impl XmlWriter {
    #[inline]
    pub(super) fn close_pending_attrs(&mut self) {
        if self.state == ElementState::InAttributes {
            self.buffer.push(b'>');
            self.state = ElementState::InContent;
        }
    }

    #[inline]
    pub(super) fn close_pending_attrs_before_child(&mut self) {
        if self.state == ElementState::InAttributes {
            self.buffer.push(b'>');
            if self.pretty {
                self.buffer.push(b'\n');
            }
            self.state = ElementState::InContent;
        }
    }

    #[inline]
    pub(super) fn close_pending_attrs_without_state_update(&mut self) {
        if self.state == ElementState::InAttributes {
            self.buffer.push(b'>');
        }
    }

    /// Write indentation spaces.
    #[inline]
    pub(super) fn write_indent(&mut self) {
        for _ in 0..self.indent_level {
            self.buffer.extend_from_slice(b"  ");
        }
    }

    #[inline]
    pub(super) fn write_indent_after_pretty_newline(&mut self) {
        if self.pretty {
            let needs_indent = !self.buffer.is_empty() && self.buffer.last() == Some(&b'\n');
            if needs_indent {
                self.write_indent();
            }
        }
    }

    #[inline]
    pub(super) fn push_element(&mut self, prefix: Option<&str>, name: &str) {
        self.element_stack.push(prefix, name);
        self.state = ElementState::InAttributes;
        self.indent_level += 1;
    }

    #[inline]
    pub(super) fn pop_element(&mut self) {
        self.element_stack.pop();
        self.indent_level = self.indent_level.saturating_sub(1);
        self.state = ElementState::InContent;
    }

    #[inline]
    pub(super) fn decrement_indent(&mut self) {
        self.indent_level = self.indent_level.saturating_sub(1);
    }
}

/// The names of the open elements, in one buffer: a worksheet opens one for every cell.
#[derive(Debug, Default)]
pub(super) struct ElementNames {
    names: String,
    starts: Vec<usize>,
}

impl ElementNames {
    pub(super) fn push(&mut self, prefix: Option<&str>, name: &str) {
        self.starts.push(self.names.len());
        if let Some(prefix) = prefix {
            self.names.push_str(prefix);
            self.names.push(':');
        }
        self.names.push_str(name);
    }

    pub(super) fn pop(&mut self) {
        if let Some(start) = self.starts.pop() {
            self.names.truncate(start);
        }
    }

    pub(super) fn last(&self) -> Option<&str> {
        self.names.get(*self.starts.last()?..)
    }

    pub(super) fn len(&self) -> usize {
        self.starts.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.names.clear();
        self.starts.clear();
    }
}
