//! Keys of the word currently being typed, kept by the input service so that
//! "convert last word" can erase and retype it on another layout.
//!
//! Only key positions are stored (never characters), and the buffer never
//! leaves the input service.

/// A key press that produced (part of) a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedKey {
    pub code: u16,
    pub shift: bool,
}

#[derive(Debug, Clone)]
pub struct WordBuffer {
    keys: Vec<TypedKey>,
    max_len: usize,
}

impl Default for WordBuffer {
    fn default() -> Self {
        Self::new(64)
    }
}

impl WordBuffer {
    #[must_use]
    pub fn new(max_len: usize) -> Self {
        Self { keys: Vec::new(), max_len }
    }

    /// Record a word key. A word longer than `max_len` keeps only its tail.
    pub fn push(&mut self, key: TypedKey) {
        if self.keys.len() == self.max_len {
            self.keys.remove(0);
        }
        self.keys.push(key);
    }

    pub fn backspace(&mut self) {
        self.keys.pop();
    }

    /// Call on word separators, Enter, cursor movement, mouse clicks, focus changes.
    pub fn clear(&mut self) {
        self.keys.clear();
    }

    #[must_use]
    pub fn keys(&self) -> &[TypedKey] {
        &self.keys
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: u16) -> TypedKey {
        TypedKey { code, shift: false }
    }

    #[test]
    fn push_backspace_clear() {
        let mut buf = WordBuffer::default();
        buf.push(key(1));
        buf.push(key(2));
        buf.backspace();
        assert_eq!(buf.keys(), &[key(1)]);
        buf.clear();
        assert!(buf.is_empty());
        buf.backspace();
        assert!(buf.is_empty());
    }

    #[test]
    fn keeps_tail_when_full() {
        let mut buf = WordBuffer::new(2);
        for code in 1..=3 {
            buf.push(key(code));
        }
        assert_eq!(buf.keys(), &[key(2), key(3)]);
    }
}
