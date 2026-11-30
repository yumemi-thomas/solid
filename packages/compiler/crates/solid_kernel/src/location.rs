//! Positions and paths as they appear in generated metadata.

use std::path::{Component, Path, PathBuf};

/// Babel's `loc` for a byte offset: 1-based line, 0-based UTF-16 column. Lines end at `\n`,
/// `\r\n`, `\r`, U+2028 and U+2029, as in JavaScript.
pub fn line_column(source: &str, offset: u32) -> (usize, usize) {
    let offset = (offset as usize).min(source.len());
    let mut line = 1;
    let mut line_start = 0;
    let mut chars = source[..offset].char_indices().peekable();
    while let Some((position, ch)) = chars.next() {
        let next = match ch {
            '\r' => match chars.next_if(|&(_, next)| next == '\n') {
                Some((next_position, _)) => next_position + 1,
                None => position + 1,
            },
            '\n' => position + 1,
            '\u{2028}' | '\u{2029}' => position + ch.len_utf8(),
            _ => continue,
        };
        line += 1;
        line_start = next;
    }
    let column = source[line_start..offset].encode_utf16().count();
    (line, column)
}

/// The line starts of a source, for [`line_column`]'s answers without rescanning the source
/// before each offset.
#[derive(Debug)]
pub struct Lines {
    /// The offset after each line terminator, in order.
    starts: Vec<u32>,
}

impl Lines {
    pub fn new(source: &str) -> Self {
        let mut starts = Vec::new();
        let mut chars = source.char_indices().peekable();
        while let Some((position, ch)) = chars.next() {
            let next = match ch {
                '\r' => match chars.next_if(|&(_, next)| next == '\n') {
                    Some((next_position, _)) => next_position + 1,
                    None => position + 1,
                },
                '\n' => position + 1,
                '\u{2028}' | '\u{2029}' => position + ch.len_utf8(),
                _ => continue,
            };
            starts.push(next as u32);
        }
        Self { starts }
    }

    /// [`line_column`] of `source`, the source these lines were read from.
    pub fn line_column(&self, source: &str, offset: u32) -> (usize, usize) {
        let offset = offset.min(source.len() as u32);
        let mut line = self.starts.partition_point(|&start| start <= offset);
        let mut line_start = match line {
            0 => 0,
            line => self.starts[line - 1],
        };
        // Between the two halves of `\r\n` the `\r` alone ends the line.
        let bytes = source.as_bytes();
        let at = offset as usize;
        if at > 0 && bytes[at - 1] == b'\r' && bytes.get(at) == Some(&b'\n') {
            line += 1;
            line_start = offset;
        }
        let column = source[line_start as usize..at].encode_utf16().count();
        (line + 1, column)
    }
}

/// Node's `path.relative(root, file)` with `/` separators; `root` defaults to the working
/// directory.
pub fn relative_path(root: Option<&str>, file: &str) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let root = normalize(&cwd, root.map(Path::new).unwrap_or(&cwd));
    let file = normalize(&cwd, Path::new(file));
    let mut root_parts = root.iter().peekable();
    let mut file_parts = file.iter().peekable();
    while let (Some(a), Some(b)) = (root_parts.peek(), file_parts.peek()) {
        if a != b {
            break;
        }
        root_parts.next();
        file_parts.next();
    }
    let ups = root_parts.map(|_| "..".into());
    let downs = file_parts.map(|part| part.to_string_lossy());
    ups.chain(downs).collect::<Vec<_>>().join("/")
}

/// Node's `path.resolve`: joined onto `cwd`, with `.` and `..` folded.
fn normalize(cwd: &Path, path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let mut result = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Lines, line_column};

    #[test]
    fn counts_javascript_line_terminators_and_utf16_columns() {
        for terminator in ["\n", "\r", "\r\n", "\u{2028}", "\u{2029}"] {
            let source = format!("é🚀{terminator}a🚀z");
            let next_line = "é🚀".len() + terminator.len();
            for (offset, line, column) in [
                (0, 1, 0),
                (2, 1, 1),
                (6, 1, 3),
                (next_line, 2, 0),
                (next_line + 1, 2, 1),
                (next_line + 5, 2, 3),
                (source.len(), 2, 4),
            ] {
                assert_eq!(line_column(&source, offset as u32), (line, column));
            }
        }
        assert_eq!(line_column("a\r\nb", 2), (2, 0));
        assert_eq!(line_column("", 0), (1, 0));
    }

    #[test]
    fn lines_answer_as_line_column_does() {
        let source = "é🚀\na\r\nb\rc\u{2028}d\u{2029}e🚀\r\n\n\rz";
        let lines = Lines::new(source);
        for (offset, _) in source.char_indices().chain([(source.len(), ' ')]) {
            assert_eq!(
                lines.line_column(source, offset as u32),
                line_column(source, offset as u32),
                "offset {offset}"
            );
        }
        assert_eq!(Lines::new("").line_column("", 0), (1, 0));
    }
}
