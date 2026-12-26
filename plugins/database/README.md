# Database

English · [简体中文](README.zh-CN.md)

Browse SQLite files and PostgreSQL, MySQL and MariaDB servers in Winc and run queries, without
changing any data. Once approved, the plugin opens `*.db`, `*.db3`, `*.sqlite`, `*.sqlite3`,
`*.s3db` and `*.sl3` files. Use **Open With** to open such a file another way. A file that does not
start with the SQLite 3 header shows a message instead of a table. The plugin asks for access to all
files so that **Use SQL from Editor** also works on a file outside a project folder. It runs editor
commands to place query results beside the query.

Database files and the `-wal`, `-shm` and `-journal` files beside them get icons of their own.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-database` (`winc-database.exe`
on Windows) on the computer running Winc. SQLite and the clients for the servers are built
into the program, so nothing else needs to be installed. For an SSH project, Winc copies a SQLite
file of up to 256 MiB to this computer first.

## Connecting to a server

Open **Database Server** from the command palette, or from the toolbar of a `.sql`, `.env` or
`.env.local` file.

- The right side lists the variables in `.env.local` and `.env` of the project folder that hold a
  `postgres://`, `postgresql://`, `mysql://` or `mariadb://` URL. Pick one to connect. The list
  shows neither the user nor the password. Without such a variable, and for SSH projects, it shows
  example addresses to start from.
- The first field takes such a URL. A password in **Password** replaces the one in the URL and may
  hold any character. For a listed address it counts only when the address has none.

The connection starts from the computer running Winc, also for an SSH project. The plugin saves
neither the address nor the password. Closing the tab or **Disconnect** ends the connection. A
connection that the server has ended is made again with the next step.

`sslmode` or `ssl-mode` in the URL sets the encryption:

| Value                                        | Connection                                               |
| -------------------------------------------- | -------------------------------------------------------- |
| `disable`                                    | Without TLS                                              |
| none, `allow`, `prefer`                      | With TLS if the server has it                            |
| `require`                                    | Only with TLS, the certificate is not checked            |
| `verify-ca`, `verify-full`, `verify-identity` | Only with TLS, certificate and host name must be valid   |

Certificates are checked against the public authorities built into the program, so a private
certificate authority does not work with the last row.

## Browsing

Pick a table or view at the top. Its tabs are:

- **Data** shows the rows a page at a time, with their number at the bottom. **Filter** keeps the
  rows where any column but a binary one contains the typed text. Press Enter to apply it. `%` and
  `_` match themselves. SQLite ignores case for ASCII letters only. To sort the rows by a
  column, pick it in the menu at the top right, which shows **No sorting** until then.
- **Structure** lists the columns with their type, not null flag, default value and primary key on
  the left. The parts of a longer key are numbered. On the right it lists the indexes and shows the
  `CREATE` statements of the table, its indexes and triggers. For PostgreSQL it shows the constraints
  and indexes of a table and the definition of a view.
- **Query** runs SQL.

`NULL` stands for a missing value. A blob shows its size instead of its bytes. **Refresh** reads
everything again.

## Queries

The **Query** tab runs one SQL statement. Press **Run** or Shift+Enter. The result, up to 100 rows,
opens as its own tab in the next split, or in a new one on the right, and each further run refreshes
that tab. **Run** also brings it back to the front there.

**Use SQL from Editor** copies the selection in the last used text document, or the statement at the
cursor. **Cancel** appears while a statement takes longer. Tabs that were read before can be opened
meanwhile.

## Read-only access

Only statements that read data run in the **Query** tab.

- PostgreSQL runs them in a read-only transaction that is always rolled back.
- MySQL and MariaDB do the same. A statement must also start with `SELECT`, `WITH`, `SHOW`,
  `EXPLAIN`, `DESCRIBE`, `DESC`, `TABLE` or `VALUES`, because statements such as `DROP TABLE` end a
  transaction there.

A function called in a query can still have effects outside the tables, such as ending another
session. Use an account with few rights for a server that matters.

A SQLite file is opened with SQLite's read-only flag and `PRAGMA query_only`, so the plugin cannot
write to it. A database in WAL mode that no program has open is read without locks, so SQLite
creates no `-wal` or `-shm` file beside it. A database another program is using is read with the
usual shared locks. Each step opens the file again, so it shows the changes committed until then.
The copy of a remote file is read again with **Refresh**, and lacks the changes that are still in
its `-wal` file.

## Limits

- The list holds the first 1,000 tables and views by name.
- Data pages show up to 100 rows and the first 256 columns, and at most 10,000 cells.
  A wider table shows fewer rows per page. Rows can be sorted by the shown columns only.
  The filter searches every column that is not binary, shown or not.
- A value shows at most 120 characters on a data page, with line breaks as spaces, and 2,000 in a
  query result. When a page holds a lot of text, long values are shortened further so the page stays
  under Winc's text limit. Shortened values end with `…`.
- Row counts stop at 1,000,000 and show `1,000,000+` beyond that.
- A SQLite column with a collation defined by another program is ordered by its bytes.
  A query that needs the collation shows an error, because its result could be wrong.
- Sorting or filtering a very large table reads the whole table, which can take a while.
