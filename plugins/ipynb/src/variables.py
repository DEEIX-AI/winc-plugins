"""在独立的命名空间中读取变量快照。"""

import sys
import json
from itertools import islice

# 数组和表一页的行数和列数。
ROWS, COLS = 12, 5


def module(name):
    obj = sys.modules.get(name)
    return vars(obj) if type(obj) is type(sys) else {}


ipython = module("IPython.core.getipython").get("get_ipython")
shell = ipython() if ipython is not None else None
snapshot = dict.copy(shell.user_ns if shell is not None else namespace)
hidden = {"In", "Out", "exit", "quit", "get_ipython"}
if shell is not None:
    hidden.update(k for k in dict.copy(shell.user_ns_hidden) if type(k) is str)

np = module("numpy")
pd = module("pandas")
pl = module("polars")
torch = module("torch")
floats = tuple(np.get(name) for name in (
    "float16", "float32", "float64", "longdouble", "complex64", "complex128", "clongdouble",
))
scalars = tuple(np.get(name) for name in (
    "bool_", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32",
    "uint64", "longlong", "ulonglong", "datetime64", "timedelta64",
))
indices = tuple(pd.get(name) for name in (
    "Index", "RangeIndex", "DatetimeIndex", "TimedeltaIndex", "PeriodIndex",
    "CategoricalIndex", "IntervalIndex", "MultiIndex",
))
arrays = module("pandas.arrays")
pandas_arrays = tuple(arrays.get(name) for name in (
    "StringArray", "IntegerArray", "FloatingArray", "BooleanArray",
    "DatetimeArray", "TimedeltaArray", "PeriodArray", "Categorical", "IntervalArray",
))
dt = module("datetime")
paths = module("pathlib")
collections = module("collections")
mappings = (dict, collections.get("OrderedDict"), collections.get("defaultdict"), collections.get("Counter"))
sequences = (list, range, collections.get("deque"))
containers = mappings + sequences + (tuple, set, frozenset)
decimal = module("decimal").get("Decimal")
fraction = module("fractions").get("Fraction")
uuid = module("uuid").get("UUID")


def known(t, classes):
    # 不调用元类的相等比较。
    return any(t is cls for cls in classes)


def clip(s, limit):
    s = s if len(s) <= limit else s[:limit - 1] + "…"
    return s.encode("utf-8", "replace").decode()


def typename(x):
    # 直接使用 type 的描述符，绕过元类的属性访问。
    name = type.__dict__["__name__"].__get__(type(x))
    return clip(name, 64) if type(name) is str else "?"


def join(*parts):
    return " · ".join(part for part in parts if part)


def value(x, limit=120, depth=0, compact=False, preview=False):
    t = type(x)
    # 396 位二进制数最多占 120 位十进制数字。
    if t is int and x.bit_length() > 396:
        return labels["bits"].format(count=f"{x.bit_length():,}")
    if x is None or t is int or t is bool:
        return clip(repr(x), limit)
    if t is float or t is complex or known(t, floats):
        return clip(format(x, ".6g") if compact else str(x), limit)
    if t is str or t is np.get("str_"):
        return clip(repr(str.__getitem__(x, slice(limit + 1))), limit)
    if t is bytes or t is bytearray or t is np.get("bytes_"):
        return clip(repr(x[:limit + 1]), limit)
    if t is decimal:
        # C 实现按存储大小限制系数，纯 Python 实现直接检查数字串。
        digits = getattr(x, "_int", "")
        if x.__sizeof__() > 256 or type(digits) is not str or len(digits) > 256:
            return "…"
        return clip(str(x), limit)
    if t is fraction:
        if any(type(n) is not int or n.bit_length() > 396 for n in (x.numerator, x.denominator)):
            return "…"
        return clip(str(x), limit)
    if known(t, (dt.get("datetime"), dt.get("time"))):
        if x.tzinfo is None or type(x.tzinfo) is dt.get("timezone"):
            return clip(str(x), limit)
    if known(t, (paths.get("PosixPath"), paths.get("WindowsPath"))):
        # 只用普通字符串重建路径，避免读取用户修改的缓存。
        parts = getattr(x, "_raw_paths", None)
        if parts is not None:
            if type(parts) is not list or len(parts) > 256 or any(type(p) is not str for p in parts):
                return "…"
            if sum(map(len, parts)) > 4096:
                return "…"
            x = t(*parts)
        return clip(str(x), limit)
    if (known(t, scalars) or t is pd.get("Period") or t is dt.get("date")
            or t is dt.get("timedelta") or (t is uuid and type(x.int) is int and x.int.bit_length() <= 128)):
        return clip(str(x), limit)
    if known(t, containers):
        if depth >= 3:
            return "…"
        items = []
        mapping = known(t, mappings)
        # OrderedDict.items() 会再次调用键的哈希方法。
        for item in islice(dict.items(x) if mapping else x, 4):
            if mapping:
                k, v = item
                part = value(k, 48, depth + 1, compact) + ": " + value(v, 96, depth + 1, compact)
            else:
                part = value(item, min(limit, 96), depth + 1, compact)
            items.append(part)
        if len(x) > 4:
            items.append("…")
        if not items and t is set:
            return "set()"
        left, right = "[]" if known(t, sequences) else "()" if t is tuple else "{}"
        if t is tuple and len(items) == 1:
            right = ",)"
        return clip(left + ", ".join(items) + right, limit)
    return "" if preview else "<" + typename(x) + ">"


def readable(data):
    if type(data) is np.get("ndarray"):
        return data.itemsize <= 4096 and data.dtype.kind in "biufcmMOSU"
    return known(type(data), pandas_arrays)


def cell(data, i):
    # 直接取时间值，不调用用户时区的方法。
    if known(type(data), (arrays.get("DatetimeArray"), arrays.get("TimedeltaArray"))):
        return data._ndarray[i]
    if type(data) is arrays.get("Categorical"):
        code = int(data.codes[i])
        return index_item(data.categories, code) if code >= 0 else None
    if type(data) is arrays.get("IntervalArray"):
        return index_item(data.left, i), index_item(data.right, i)
    if readable(data):
        return data[i]
    return "…"


def safe_axis(index):
    # 普通 Index 可能由用户定义的扩展数组构成。
    if type(index) is pd.get("Index"):
        return readable(index._values)
    return known(type(index), indices)


def index_item(index, i):
    if type(index) is pd.get("RangeIndex"):
        return index[i]
    if type(index) is pd.get("MultiIndex"):
        # MultiIndex 的 _values 会构造整个数组。
        if index.nlevels > 6:
            return "…"
        return tuple(index_item(level, int(codes[i])) if codes[i] >= 0 else None
                     for level, codes in zip(index._levels, index.codes))
    if known(type(index), indices):
        return cell(index._values, i)
    return "…"


def label(x):
    return clip(x, 48) if type(x) is str else value(x, 48, compact=True)


def polars_item(data, i):
    dtype = typename(data.dtype)
    if dtype == "String":
        return data.slice(i, 1).str.slice(0, 80)[0]
    if dtype in ("Boolean", "Float32", "Float64", "Int8", "Int16", "Int32", "Int64",
                 "Int128", "UInt8", "UInt16", "UInt32", "UInt64"):
        return data[i]
    return "…"


def pandas_dtype(data):
    # 时区名称可能调用用户的 __str__。
    if type(data) is arrays.get("DatetimeArray"):
        data = data._ndarray
    return data.dtype.name


def numeric(dtype):
    # 右对齐的列只含整数和浮点数。
    return dtype.replace("torch.", "").lower().rstrip("0123456789") in ("int", "uint", "float", "longdouble")


def memory(size):
    if size < 1024:
        return f"{size} B"
    for unit in ("KB", "MB", "GB", "TB", "PB", "EB"):
        size /= 1024
        if size < 1024:
            break
    return f"{size:.1f} {unit}"


def frame_column(x, i):
    """返回一列的名称、类型和取值函数。"""
    if type(x) is pd.get("DataFrame"):
        name = label(index_item(x.columns, i))
        data = x._mgr.iget_values(i)
        if not readable(data):
            return name, typename(data), lambda j: "…"
        return name, pandas_dtype(data), lambda j: cell(data, j)
    data = x.to_series(i)
    return clip(data.name, 48), typename(data.dtype), lambda j: polars_item(data, j)


def grid(rows, cols, start, name, column):
    """取出 start 所在的一页。cols 为 0 时只有一列，没有列标。"""
    row = min(start[0], (rows - 1) // ROWS * ROWS)
    col = min(start[1], max(cols - 1, 0) // COLS * COLS)
    last = min(row + ROWS, rows)
    columns = [column(c) for c in range(col, min(col + COLS, max(cols, 1)))]
    body = [[name(r)] + [show(get(r)) for _, _, get in columns] for r in range(row, last)]
    return {
        "head": [[clip(title, 48), dtype] for title, dtype, _ in columns] if cols else [],
        "right": [numeric(dtype) for _, dtype, _ in columns],
        "body": body,
        "page": [row, rows, col, cols],
    }


def show(x):
    # 单元格中的文本不加引号。
    if type(x) is str or type(x) is np.get("str_"):
        return clip(str.__getitem__(x, slice(49)), 48)
    if type(x) is np.get("datetime64"):
        text = str(x).replace("T", " ")
        return text.rstrip("0").rstrip(".") if "." in text else text
    return value(x, 48, compact=True)


def tensor_grid(x, start, dtype, get):
    """最后一维作列，前面各维合成行。"""
    shape = tuple(x.shape)
    cols = shape[-1] if len(shape) > 1 else 0
    lead = shape[:-1] if cols else shape
    rows = 1
    for size in lead:
        rows *= size

    def place(r):
        coords = []
        for size in reversed(lead):
            r, offset = divmod(r, size)
            coords.append(offset)
        return tuple(reversed(coords))

    def name(r):
        return ", ".join(map(str, place(r)))

    def column(c):
        return str(c), dtype, lambda r: get(place(r) + ((c,) if cols else ()))

    result = grid(rows, cols, start, name, column)
    result["head"] = [[title, ""] for title, _ in result["head"]]
    return result


def nested(x):
    # 数组和表放在容器中时显示形状，不显示内容。
    return value(x, 96, compact=True, preview=True) or describe(x)[0]["detail"]


def kind_of(t):
    if known(t, containers):
        return "containers"
    if t is str or t is bytes or t is bytearray or known(t, (
            np.get("str_"), np.get("bytes_"), paths.get("PosixPath"), paths.get("WindowsPath"))):
        return "text"
    if (known(t, indices) or known(t, pandas_arrays) or known(t, (
            np.get("ndarray"), torch.get("Tensor"), pd.get("DataFrame"), pd.get("Series"),
            pl.get("DataFrame"), pl.get("Series")))):
        return "arrays"
    if (known(t, (type(None), bool, int, float, complex, decimal, fraction, uuid, pd.get("Period"),
                  dt.get("datetime"), dt.get("date"), dt.get("time"), dt.get("timedelta")))
            or known(t, floats) or known(t, scalars)):
        return "scalars"
    return "objects"


def describe(x, start=None):
    """返回变量的一行说明，以及展开后的内容。start 为空时不读取内容。"""
    t = type(x)
    row = {"detail": typename(x), "kind": kind_of(t)}
    size = preview = ""
    count = 0
    view = None
    if t is np.get("ndarray") or t is torch.get("Tensor"):
        size = " × ".join(f"{d:,}" for d in x.shape)
        numpy = t is np.get("ndarray")
        preview = x.dtype.name if numpy else str(x.dtype)
        if x.ndim and (readable(x) if numpy else x.device.type == "cpu" and x.layout is torch.get("strided")):
            count = x.size if numpy else x.numel()
        if start and count:
            view = tensor_grid(x, start, preview, x.__getitem__ if numpy else lambda at: x[at].item())
        if count:
            preview = join(preview, memory(x.nbytes if numpy else count * x.element_size()))
    elif t is pd.get("DataFrame") or t is pl.get("DataFrame"):
        pandas = t is pd.get("DataFrame")
        if pandas and not (safe_axis(x.index) and safe_axis(x.columns)):
            return row, None
        rows, cols = x.shape
        size = f"{rows:,} × {cols:,}"
        count = rows * cols
        if start and count:
            view = grid(rows, cols, start, lambda r: label(index_item(x.index, r)) if pandas else str(r),
                        lambda c: frame_column(x, c))
    elif t is pd.get("Series") or t is pl.get("Series") or known(t, indices):
        if t is pl.get("Series"):
            preview = typename(x.dtype)
        elif not safe_axis(x.index if t is pd.get("Series") else x):
            return row, None
        elif known(t, (pd.get("RangeIndex"), pd.get("MultiIndex"))):
            preview = x.dtype.name
        else:
            data = x._values
            if not readable(data):
                return row, None
            preview = pandas_dtype(data)
        count = len(x)
        size = f"{count:,}"
        if start and count:
            if t is pd.get("Series"):
                name, get = lambda r: label(index_item(x.index, r)), lambda r: cell(data, r)
            elif t is pl.get("Series"):
                name, get = str, lambda r: polars_item(x, r)
            else:
                name, get = str, lambda r: index_item(x, r)
            view = grid(count, 0, start, name, lambda c: ("", preview, get))
    else:
        preview = value(x, preview=True)
        if known(t, containers):
            count = len(x)
            size = f"{count:,}"
            if start and count:
                mapping = known(t, mappings)
                pairs = list(islice(dict.items(x) if mapping else enumerate(x), 50))
                view = {
                    "body": [[value(k, 48) if mapping else str(k), nested(v)] for k, v in pairs],
                    "right": [all(type(v) in (int, float) for _, v in pairs)],
                }
        elif t is str and preview.endswith("…"):
            size = f"{len(x):,}"
            count = 1
            if start:
                view = {"text": clip(x, 1000)}
        elif t is bytes or t is bytearray:
            size = f"{len(x):,}"
    row["detail"] = join(row["detail"], clip(size, 96), preview)
    if count:
        row["expandable"] = True
    if view is not None:
        view["count"] = len(x) if "page" not in view else 0
    return row, view


def collect():
    # 只在普通字符串构成的字典中查找，避免比较自定义键。
    variables = {}
    for name, x in snapshot.items():
        if type(name) is not str or name.startswith("_") or name in hidden or callable(x):
            continue
        bases = type.__dict__["__mro__"].__get__(type(x))
        if not known(type(sys), bases):
            variables[name] = x
    total = len(variables)
    if query is not None:
        needle = query.casefold() if total > threshold else ""
        names = [n for n in variables if not needle or needle in n.casefold()]
        names.sort(key=str.casefold)
    else:
        names = variables
    rows = []
    for name in names:
        token = clip(name, 256)
        if token != name:
            token = token[:236] + f"…{hash(name):x}"
        if query is None and token not in targets:
            continue
        x = variables[name]
        try:
            row, view = describe(x, targets.get(token))
            if view is not None:
                row["view"] = view
        except Exception:
            row = {"detail": typename(x), "kind": kind_of(type(x))}
        row["name"] = token
        rows.append(row)
        if len(rows) == 500:
            break
    return {"total": total, "matched": len(names), "rows": rows}


# IPython 在 text/plain 中返回字符串的 Python 字面量。
result = json.dumps(collect(), separators=(",", ":")).replace("'", r"\u0027")
del snapshot
