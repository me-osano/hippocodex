//! Slash-command table and query filtering for the notes editor.

#[derive(Clone, Copy)]
pub(super) enum SlashCommandKind {
    Paragraph,
    Heading(i64),
    CodeBlock,
    BulletList,
    OrderedList,
    TaskList,
    Blockquote,
    Divider,
    Table,
}

#[derive(Clone, Copy)]
pub(super) struct SlashCommand {
    pub(super) name: &'static str,
    pub(super) alias: &'static str,
    pub(super) label: &'static str,
    pub(super) description: &'static str,
    pub(super) kind: SlashCommandKind,
}

pub(super) const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "paragraph",
        alias: "p",
        label: "Paragraph",
        description: "Plain text block",
        kind: SlashCommandKind::Paragraph,
    },
    SlashCommand {
        name: "h1",
        alias: "heading1",
        label: "Heading 1",
        description: "Large section heading",
        kind: SlashCommandKind::Heading(1),
    },
    SlashCommand {
        name: "h2",
        alias: "heading2",
        label: "Heading 2",
        description: "Section heading",
        kind: SlashCommandKind::Heading(2),
    },
    SlashCommand {
        name: "h3",
        alias: "heading3",
        label: "Heading 3",
        description: "Small heading",
        kind: SlashCommandKind::Heading(3),
    },
    SlashCommand {
        name: "code",
        alias: "codeblock",
        label: "Code block",
        description: "Monospaced block",
        kind: SlashCommandKind::CodeBlock,
    },
    SlashCommand {
        name: "bullet",
        alias: "ul",
        label: "Bullet list",
        description: "Unordered list",
        kind: SlashCommandKind::BulletList,
    },
    SlashCommand {
        name: "ordered",
        alias: "ol",
        label: "Numbered list",
        description: "Ordered list",
        kind: SlashCommandKind::OrderedList,
    },
    SlashCommand {
        name: "task",
        alias: "todo",
        label: "Task list",
        description: "Checklist",
        kind: SlashCommandKind::TaskList,
    },
    SlashCommand {
        name: "quote",
        alias: "blockquote",
        label: "Blockquote",
        description: "Quoted block",
        kind: SlashCommandKind::Blockquote,
    },
    SlashCommand {
        name: "divider",
        alias: "hr",
        label: "Divider",
        description: "Horizontal rule",
        kind: SlashCommandKind::Divider,
    },
    SlashCommand {
        name: "table",
        alias: "",
        label: "Table",
        description: "Insert a 3×3 table",
        kind: SlashCommandKind::Table,
    },
];

pub(super) fn slash_commands(query: &str) -> Vec<SlashCommand> {
    SLASH_COMMANDS
        .iter()
        .copied()
        .filter(|command| {
            command.name.starts_with(query)
                || (!command.alias.is_empty() && command.alias.starts_with(query))
        })
        .collect()
}
