//! Reading a file of the Workspace for an interface to show.

use std::io;
use std::path::Path;

use super::lines::highlight;
use crate::protocol::CodeLine;

/// Reads the file at `path` under `workspace` and returns its lines, every character tagged for
/// an interface to draw. An absolute `path` is read as it is, so a person can look beyond the
/// Workspace, which shows them nothing their own machine would not.
///
/// # Errors
/// Fails if the file cannot be read, or holds something other than UTF-8 text.
pub fn highlight_file(workspace: &Path, path: &Path) -> io::Result<Vec<CodeLine>> {
    let text = std::fs::read_to_string(workspace.join(path))?;
    Ok(highlight(&path.to_string_lossy(), &text))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::protocol::SpanKind;

    #[test]
    fn a_file_is_read_relative_to_the_workspace_and_recognized_by_its_name() {
        let workspace = TempDir::new().unwrap();
        fs::create_dir(workspace.path().join("src")).unwrap();
        fs::write(workspace.path().join("src/lib.rs"), "let a = 1;\n").unwrap();

        let lines = highlight_file(workspace.path(), Path::new("src/lib.rs")).unwrap();

        let keyword = lines[0].spans.iter().find(|span| span.text == "let");
        assert_eq!(keyword.map(|span| span.kind), Some(SpanKind::Keyword));
    }

    #[test]
    fn an_absolute_path_is_read_as_it_is() {
        let elsewhere = TempDir::new().unwrap();
        let file = elsewhere.path().join("notes.txt");
        fs::write(&file, "beyond\n").unwrap();
        let workspace = TempDir::new().unwrap();

        let lines = highlight_file(workspace.path(), &file).unwrap();

        assert_eq!(lines[0].spans[0].text, "beyond");
    }

    #[test]
    fn a_missing_file_and_a_file_that_is_not_text_fail() {
        let workspace = TempDir::new().unwrap();
        let missing = highlight_file(workspace.path(), Path::new("gone.rs"));
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);

        fs::write(workspace.path().join("raw.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let unreadable = highlight_file(workspace.path(), Path::new("raw.bin"));
        assert_eq!(unreadable.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
