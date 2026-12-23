# Database

English · [简体中文](README.zh-CN.md)

Browse SQLite files and PostgreSQL, MySQL and MariaDB servers in Winc and run queries, without
changing any data. Once approved, the plugin opens `*.db`, `*.sqlite` and `*.sqlite3` files. Use
**Open With** to open such a file another way. A file that does not start with the SQLite 3
header shows a message instead of a table.

The manifest requires Winc `>=0.4.0`.

## Requirements

The plugin runs the native program `.winc-bin/winc-database` (`winc-database.exe`
on Windows) on the computer running Winc. SQLite and the clients for the servers are built
into the program, so nothing else needs to be installed. For an SSH project, Winc copies a SQLite
file to this computer first.

## Connecting to a server

Open **Database Server** from the toolbar of a `.sql` file.

- **In this project** lists the variables in `.env.local` and `.env` of the project folder that
  hold a `postgres://`, `postgresql://`, `mysql://` or `mariadb://` URL. Pick one to connect. The
  list shows neither the user nor the password. It is left out for SSH projects.
- **Address** takes such a URL. A password in **Password** replaces the one in the URL.

The connection starts from the computer running Winc, also for an SSH project. The plugin saves
neither the address nor the password. Closing the tab or **Disconnect** ends the connection.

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

Pick a table or view from the **Table** list. The **Data** tab shows its rows a page at a time.
**Previous** and **Next** move between pages and the line between them counts the rows.

- **Sort by** orders the rows by one column, ascending or descending.
- **Filter** keeps the rows where any text column contains the typed text. Press Enter to
  apply it. `%` and `_` match themselves. Case is ignored for ASCII letters only.
- `NULL` stands for a missing value. A blob shows its size instead of its bytes.

The **Structure** tab lists the columns with their type, not null flag, default value and
position in the primary key, then the indexes and the `CREATE` statements of the table,
its indexes and triggers. For PostgreSQL it shows the constraints and indexes of a table and the
definition of a view.

## Queries

The **Query** tab runs one SQL statement and shows up to 100 rows. Press **Run** or Shift+Enter.
**Use SQL from Editor** copies the selection in the last used text document, or its whole text.
**Cancel** appears while a statement takes longer.

## Read-only access

Only statements that read data run in the **Query** tab.

- PostgreSQL runs them in a read-only transaction that is always rolled back.
- MySQL and MariaDB do the same. A statement must also start with `SELECT`, `WITH`, `SHOW`,
  `EXPLAIN`, `DESCRIBE`, `DESC`, `TABLE` or `VALUES`, because statements such as `DROP TABLE` end a
  transaction there.

A function called in a query can still have effects outside the tables, such as ending another
session. Use an account with few rights for a server that matters.

A SQLite file is opened with SQLite's read-only flag and `PRAGMA query_only`, so the plugin
cannot write to it. A database in WAL mode that no program has open is read without locks,
so SQLite creates no `-wal` or `-shm` file beside it. A database another program is using
is read with the usual shared locks and shows that program's committed changes on the next
page, sort or filter.

## Limits

- The **Table** list holds the first 1,000 tables and views by name.
- Data pages show up to 100 rows and the first 256 columns, and at most 10,000 cells.
  A wider table shows fewer rows per page. **Sort by** lists the shown columns. The filter
  searches every text column, shown or not.
- A value shows at most 2,000 characters. When a page holds a lot of text, long values are
  shortened further so the page stays under Winc's text limit. Shortened values end with `…`.
- Row counts stop at 1,000,000 and show `1000000+` beyond that.
- Sorting or filtering a very large table reads the whole table, which can take a while.
