# Changelog

## 1.4.0

- Python code cells use the language servers of Winc: diagnostics, completion, hover text, signature
  help, Go to Definition and Rename Symbol. The cells of a notebook form one document in their order,
  so a cell knows the names and imports of the cells before it. While a kernel runs, imports are
  looked up in its environment. Needs Winc 0.4.408 or later and a Python language server.
- Output regions with formulas or Markdown follow the interface font size as well.
- The message about a failed cell names the notebook also when it is on a host.

## 1.3.0

- **Run all above** and **Run all below** in the menu of a cell run the code cells before it, or the
  cell and the ones after it.
- **Collapse code** in the menu shows only the first line of a code cell. The state is saved in the
  notebook, and JupyterLab shows the cell the same way.
- Output regions follow the interface font size, so long text is no longer cut off at larger sizes.
  Scrolling an output to its end no longer moves the page. Both need Winc 0.4.408 or later.
- There is more space between the code and the output of a cell.

## 1.2.0

- The output of a cell has a background and padding.
- Text output shows from its first line after the cell has finished, and errors and warnings get
  enough height.
- **Run all** shows every Markdown cell as a preview.

## 1.1.0

- The variables panel groups variables by kind and shows the content of an open row below it. Arrays,
  Series and DataFrames appear as a grid with buttons to move through rows and columns.
- Notebooks of SSH hosts, WSL distributions and Docker containers run on the host. The kernel list
  shows the kernels and Python environments of the host, and kernels of this computer stay available
  as a choice.

## 1.0.1

- Open an empty `.ipynb` file as a new notebook with one code cell instead of reporting invalid JSON.

## 1.0.0

- Open, edit, run and save Jupyter notebooks in a Winc page, with Python kernels started on first run.
- Native outputs: text with ANSI colors, images, SVG, tables, math, plotly, vega-lite and matplotlib
  charts, animations and ipywidgets.
- Output regions of a fixed height, so running a cell again never moves the page.
- Run, interrupt, restart and clear buttons in the toolbar, and a file icon.
- Large notebooks open with a small first render, outputs are coalesced and saves rewrite only what
  changed.
- Chinese text, tables and plots work out of the box. English and Simplified Chinese interface text.
