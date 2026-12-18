//! Parser options. Every inih compile-time `#define` is a field here.

/// Parser options, equivalent to inih's `INI_*` preprocessor defines.
///
/// The [`Default`] value is exactly inih's default configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Allow multi-line values (`INI_ALLOW_MULTILINE`, default on).
    ///
    /// A non-blank line that starts with whitespace continues the value of the
    /// previous name; the handler is called again with the same name.
    pub multiline: bool,
    /// Allow a UTF-8 BOM at the start of the input (`INI_ALLOW_BOM`, default on).
    pub allow_bom: bool,
    /// Characters that start a comment at the start of a line
    /// (`INI_START_COMMENT_PREFIXES`, default `";#"`).
    pub start_comment_prefixes: String,
    /// Allow inline comments (`INI_ALLOW_INLINE_COMMENTS`, default on).
    pub inline_comments: bool,
    /// Characters that start an inline comment (`INI_INLINE_COMMENT_PREFIXES`,
    /// default `";"`). An inline comment must come after whitespace.
    pub inline_comment_prefixes: String,
    /// Size of the line buffer, including the terminator (`INI_MAX_LINE`,
    /// default 200). Must be at least 2.
    pub max_line: usize,
    /// Maximum size of a section name including the terminator
    /// (`INI_MAX_SECTION`, default 50). Longer names are truncated.
    pub max_section: usize,
    /// Maximum size of a name including the terminator (`INI_MAX_NAME`,
    /// default 50). Only the *continuation* name is truncated; the name given
    /// to the handler is never truncated (same as inih).
    pub max_name: usize,
    /// Stop at the first error instead of parsing on (`INI_STOP_ON_FIRST_ERROR`,
    /// default off).
    pub stop_on_first_error: bool,
    /// Call the handler for every new section, with no name and no value
    /// (`INI_CALL_HANDLER_ON_NEW_SECTION`, default off).
    pub call_handler_on_new_section: bool,
    /// Accept a name without `=` or `:` and call the handler with no value
    /// (`INI_ALLOW_NO_VALUE`, default off).
    pub allow_no_value: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            multiline: true,
            allow_bom: true,
            start_comment_prefixes: ";#".to_string(),
            inline_comments: true,
            inline_comment_prefixes: ";".to_string(),
            max_line: 200,
            max_section: 50,
            max_name: 50,
            stop_on_first_error: false,
            call_handler_on_new_section: false,
            allow_no_value: false,
        }
    }
}

impl Config {
    /// Panic if an option cannot work, like inih does through `assert()` (but
    /// inih would read out of bounds instead of panicking).
    pub(crate) fn validate(&self) {
        assert!(self.max_line >= 2, "max_line must be at least 2");
        assert!(self.max_section >= 1, "max_section must be at least 1");
        assert!(self.max_name >= 1, "max_name must be at least 1");
    }
}
