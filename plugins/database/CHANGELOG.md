# Changelog

## 1.0.1

- Open the result page beside the query at once. Needs Winc 0.4.408 or later.

## 1.0.0

- Open `*.db`, `*.db3`, `*.sqlite`, `*.sqlite3`, `*.s3db` and `*.sl3` files read-only in a Winc
  page.
- Show icons for these files and for the `-wal`, `-shm` and `-journal` files beside them.
- Pick a table or view, page through its rows, sort by a column and filter all columns but binary
  ones.
- See the columns, indexes and definition of each table and view side by side.
- Connect to PostgreSQL, MySQL and MariaDB servers by URL or from the `.env` files of the project.
- Run a single read-only SQL statement and cancel it, or take the statement at the cursor of a
  document.
- See query results in a tab beside the query, which each run refreshes.
- English and Simplified Chinese interface text.
