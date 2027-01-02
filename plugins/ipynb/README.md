# ipynb Notebook

English · [简体中文](README.zh-CN.md)

Open a workspace `.ipynb` file to read, edit and run a UTF-8 nbformat 4 notebook. Winc starts the plugin when you open the first notebook. Reading and editing do not start a kernel.

## Requirements

| Program   | Platform | Used for                                    |
| --------- | -------- | ------------------------------------------- |
| `python3` | All      | The default kernel                          |

Install Python, then run `python3 -m pip install ipykernel` with the `python3` that Winc finds on
`PATH`. Other kernels work when their kernelspec is installed. If you use a virtual environment,
start Winc from a shell where it is active.

A notebook of an SSH host, a WSL distribution or a Docker container runs its kernel there, in the
folder of the notebook. The host needs Python 3 and `ipykernel`. It must run macOS or Linux, and
`ssh` must reach it without asking for a password.

After you turn the plugin on, approve its command and its access to workspace files. Open a
notebook, or use **Open With** to switch between the notebook page and the text editor.

## Work with a notebook

- The buttons between the tab and the page run all cells, interrupt the kernel, restart it and
  clear all outputs. Restarting also clears variables and disconnects live widgets.
- Open **Variables** from the status bar to inspect the last active notebook’s Python kernel.
  From eight variables on, they are grouped by kind. Click a row with an arrow to show its content
  below it: the text, the items of a container, or a page of an array or table with buttons to move
  through its rows and columns. You can keep several rows open.
- The icon to the left of a cell runs it, stops it while it runs, or switches Markdown between
  editing and preview. The current cell’s icon is blue. Double-clicking a Markdown
  cell also edits it.
- The number under the icon is the execution count. `*` means queued or running, red means the
  cell failed, and an amber dot means the code changed after this output.
- Shift+Enter or Cmd+Enter (Ctrl+Enter outside macOS) runs the cell and moves on to the next one.
  A code cell is added at the end if needed.
- Python code cells use the language servers that Winc runs for `.py` files, such as the ones of the
  Python plugin. They show diagnostics, completion, hover text and signature help, and **Go to
  Definition** and **Rename Symbol** work across cells and files. The code cells form one document in
  their order. Lines that start with `%`, `!` or `?` and cells of another language such as `%%sql`
  are left out. Once the kernel runs, imports are looked up in its environment. Names are not
  reported as undefined in a cell that uses `display` or `get_ipython`, or that comes after a
  collapsed cell. Needs Winc 0.4.408 or later.
- In Vim and Helix mode the keys work in the editors of the cells too. Shift+Enter still runs the
  cell in every mode. Needs Winc 0.4.408 or later.
- The menu to the right of a cell adds, moves, converts or deletes cells, copies, collapses or
  clears output, and runs all code cells above it or from it downward. Running downward includes
  the cell itself, as in Jupyter; running upward does not. A code cell with more than one line can
  also be collapsed to its first line; its output stays visible and the button next to the line
  expands it again. The collapsed state is saved in the cell's `metadata.jupyter.source_hidden`,
  so the notebook opens the same way in Winc and JupyterLab. Deleted cells and cleared outputs can
  be restored from the menu or below the last cell. Changing the type asks first if it would remove
  output or attachments.
- The time of a run shows below the number of the cell, counted from the start of the cell, and stays
  there afterwards. Starting a cell again clears its earlier output and keeps the height.
- Outputs have a fixed height. The first output of a cell sets it, later runs of the same code keep
  it, and longer results scroll inside. Click the icon beside the output to expand or shrink it.
- **Run all** shows every Markdown cell as a preview and skips cells that are already waiting. The queue stops when a cell fails and the page
  scrolls to that cell. Waiting cells keep their earlier results.
- Click the kernel in the status bar to choose another kernel for this tab. The file’s kernel
  metadata stays intact. For a notebook on a host, the list shows the kernels of the host first and
  then those of this computer. A kernel of this computer cannot reach the files of the host.
- A kernel on a host ends when its page or Winc closes, or when the connection drops.
- Answer prompts below the running cell. The page shows your reply unless it is a password. Only
  output produced by the kernel is saved, including any reply your code prints.
- Use Winc’s **Save**, **Save As** and discard controls. A conflicting write leaves edits pending.
  Unchanged file ranges keep their original bytes. Saving during a run stores the output so far.
- Winc displays Markdown, LaTeX, ANSI text and errors, images, SVG, simple HTML tables, supported Plotly and Vega-Lite charts, frame animations and live ipywidgets. Hold Shift and use the mouse wheel to scroll a wide table sideways.

**Only run code you trust.** A kernel has your account’s permissions. The browser button for saved HTML shows escaped source with scripts blocked. For HTML produced by a live execution, the button opens the actual page, which can run scripts and load external resources. Opening a notebook alone never launches the browser.

## Chinese text and figures

Winc uses installed fonts to lay out Chinese and English together. Choose a code font with Chinese glyphs. The plugin sends pandas HTML tables as individual cells. For printed tables it enables East Asian width when it imports pandas in a fresh Python kernel.

At Python kernel start and restart, the plugin checks for optional matplotlib and pandas installations. With the default matplotlib font families, it tries the following fonts in order. The change affects only that kernel. You can set your own font in a cell.

| System | Font order |
| --- | --- |
| macOS | PingFang SC, Hiragino Sans GB, Songti SC |
| Windows | Microsoft YaHei, SimSun, DengXian |
| Linux | Noto Sans CJK SC, Source Han Sans SC, WenQuanYi Micro Hei |

If labels appear as boxes, install a listed font, restart the kernel and rerun the plotting cell. Existing images keep their original lettering.

## Limits and recovery

- Winc limits reads and writes to **16 MiB**, including chunked transfers. An oversized file opens with an error and cannot be saved from that tab. Clear large outputs or split the notebook in Jupyter before reopening it. If a run takes the file over the limit, clear large outputs before saving. For invalid JSON, open the file as text and repair the syntax or restore a backup.
- Scrolling near the end loads more cells until the page is full. Longer notebooks show the range of
  cells at the top. Click it to go to a cell.
- Text output follows new lines while the cell runs, and shows from its first line afterwards. Scroll up to pause following and return to the bottom to resume.
  Text over 2,000 lines or the page budget shows the last 40 lines and can be expanded.
  **Copy output** includes all retained plain text.
- Source over 100,000 characters or containing unsupported controls is protected from truncated edits. Use the text editor for those cells. Preview limits leave stored outputs intact.
- Each live stream keeps up to 262,144 characters, dropping earlier lines first. A cell keeps up to
  1,000 outputs and 12 MiB. Only retained results are saved. Winc limits bitmaps to 3,000,000 bytes
  and 16 million pixels, SVG to 2 MiB and animations to 500 frames.
- Live widgets require their kernel. Saved widget state is not replayed. Unsupported or
  oversized outputs can show a fallback or a limit notice.
