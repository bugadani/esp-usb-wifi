//! Edits one line of terminal input.

use heapless::Vec;

/// Holds the longest `join` command.
const MAX_LINE_LEN: usize = 128;

const BACKSPACE: u8 = 0x08;
const DELETE: u8 = 0x7F;

#[derive(Default)]
pub struct LineEditor {
    line: Vec<u8, MAX_LINE_LEN>,
    after_return: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    /// The byte is part of the line now. The terminal must show it.
    Added,
    /// The last character left the line.
    Erased,
    /// The byte ended the line. [`LineEditor::take`] returns it.
    Ended,
    Ignored,
}

impl LineEditor {
    pub fn push(&mut self, byte: u8) -> Input {
        let after_return = core::mem::replace(&mut self.after_return, byte == b'\r');
        match byte {
            // Some terminals send both bytes for the enter key.
            b'\n' if after_return => Input::Ignored,
            b'\r' | b'\n' => Input::Ended,
            BACKSPACE | DELETE => self.erase(),
            // Control characters, such as the start of an arrow key sequence.
            0..=0x1F => Input::Ignored,
            _ => match self.line.push(byte) {
                Ok(()) => Input::Added,
                Err(_) => Input::Ignored,
            },
        }
    }

    fn erase(&mut self) -> Input {
        while let Some(byte) = self.line.pop() {
            // UTF-8 continuation bytes belong to the character before them.
            if byte & 0xC0 != 0x80 {
                return Input::Erased;
            }
        }
        Input::Ignored
    }

    /// Returns the line and starts a new one.
    pub fn take(&mut self) -> Vec<u8, MAX_LINE_LEN> {
        core::mem::take(&mut self.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(editor: &mut LineEditor, text: &str) {
        for byte in text.bytes() {
            assert_eq!(editor.push(byte), Input::Added);
        }
    }

    #[test]
    fn a_line_ends_once_at_each_form_of_the_enter_key() {
        for enter in [b"\r".as_slice(), b"\n", b"\r\n"] {
            let mut editor = LineEditor::default();
            for line in ["scan", "status"] {
                type_in(&mut editor, line);
                let ended = enter
                    .iter()
                    .filter(|&&byte| editor.push(byte) == Input::Ended)
                    .count();
                assert_eq!(ended, 1);
                assert_eq!(editor.take(), line.as_bytes());
            }
        }
    }

    #[test]
    fn backspace_erases_a_whole_character() {
        let mut editor = LineEditor::default();
        type_in(&mut editor, "aé");

        assert_eq!(editor.push(DELETE), Input::Erased);
        assert_eq!(editor.push(BACKSPACE), Input::Erased);
        assert_eq!(editor.push(BACKSPACE), Input::Ignored);
        assert_eq!(editor.take(), b"");
    }

    #[test]
    fn a_full_line_takes_no_more_characters() {
        let mut editor = LineEditor::default();
        type_in(&mut editor, &"a".repeat(MAX_LINE_LEN));

        assert_eq!(editor.push(b'b'), Input::Ignored);
        assert_eq!(editor.take().len(), MAX_LINE_LEN);
    }
}
