# hippo-md

Markdown → sanitised block tree (pulldown-cmark, pinned GFM options:
tables, footnotes, strikethrough, tasklists, math). Single parser for
standalone `.md` files, notes import, export validation, and FTS text
extraction (NOTESEDITOR §1, ADR-0004).

Implemented: frontmatter preservation, heading slugs (deduped), nested
quotes/lists, tables with alignment, code blocks + syntect highlighting
(`highlight_code`, capped lines), math spans, footnote definitions,
allow-list HTML sanitisation (script/style contents dropped at parser
level), plain-text extraction (`document_plain_text`).

Owed: AsciiDoc adapter, own-inline-HTML → marks recognition
(`<u>`, `data-hippo-color`, `==highlight==`) in the notes importer,
import `Warning`s with source ranges (needs offset iter threaded
through), rawMarkdown nodes for unrepresentable constructs.
