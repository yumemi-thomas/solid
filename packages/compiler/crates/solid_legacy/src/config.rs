use oxc_span::SourceType;

/// What a secondary pass returns: the module, and its source map when one was asked for.
#[derive(Debug)]
pub struct PassOutput {
    pub code: String,
    pub map: Option<String>,
}

/// The dialect a secondary pass (`transformDirectives`, `transformLazy`,
/// `transformRefresh`, `transformSourceNames`) parses its input in. Those
/// passes run on what a JSX transform — this crate's, or another front end's —
/// already produced, and keep the authored filename only for path-derived
/// metadata (server-function ids hash it). So a filename Oxc knows picks its
/// dialect, and any other (`.tsrx`, another front end's `.rx`) is ordinary
/// code, parsed as TSX.
pub(crate) fn secondary_source_type(filename: Option<&str>) -> SourceType {
    filename
        .and_then(|filename| SourceType::from_path(filename).ok())
        .unwrap_or_else(SourceType::tsx)
}

pub(crate) fn source_type_for_filename(filename: Option<&str>) -> Result<SourceType, String> {
    if filename.is_some_and(|filename| filename.ends_with(".tsrx")) {
        // Secondary passes receive already-projected ordinary code but retain
        // the authored filename for stable path-derived metadata.
        return Ok(SourceType::tsx());
    }
    filename
        .map(SourceType::from_path)
        .transpose()
        .map_err(|error| error.to_string())?
        .map_or_else(|| Ok(SourceType::tsx()), Ok)
}
