# hippo-cli

> Placeholder — crate lands in M4.

The `hippo` command for scripts/agents (Kitab CLI pattern, fresh code):
`info`, `text`, `markdown`, `search`, `render`, `pages`, `merge`, `split`,
`rotate`, `compress`, `annotate` … Every command: `--json` output, stable
exit codes, help with examples, and **never mutates its input files**
(writes only to explicit `-o` targets). Golden-output tests per command.

Depends on core/pdf/store only — never on `hippo-ui`.
