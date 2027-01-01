-- Keep titles indexed once per document, independent of extracted page text.
CREATE VIRTUAL TABLE documents_fts USING fts5(
    doc_id UNINDEXED,
    title
);

INSERT INTO documents_fts (doc_id, title)
SELECT id,
       CASE
           WHEN title IS NULL OR trim(title) = '' OR title = display_name
               THEN display_name
           ELSE title || ' ' || display_name
       END
FROM documents;

-- Page text is searched separately; repeating each filename on every page
-- wastes index space and biases title ranking toward longer documents.
DROP TABLE pages_fts;
CREATE VIRTUAL TABLE pages_fts USING fts5(
    doc_id UNINDEXED,
    page UNINDEXED,
    body
);

INSERT INTO pages_fts (doc_id, page, body)
SELECT doc_id, page, text
FROM page_texts;
