"""在独立的命名空间中读取变量快照。"""

import sys
import json
from itertools import islice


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


def tensor_item(x, i):
    # 按坐标取值，不展平非连续张量。
    coords = []
    for size in reversed(x.shape):
        i, offset = divmod(i, size)
        coords.append(offset)
    return x[tuple(reversed(coords))].item()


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


def column(x, i, n):
    if type(x) is pd.get("DataFrame"):
        name = label(index_item(x.columns, i))
        data = x._mgr.iget_values(i)
        if not readable(data):
            return name, typename(data)
        dtype = pandas_dtype(data)
        cells = [cell(data, j) for j in range(min(n, 4))]
    else:
        data = x.to_series(i)
        name = clip(data.name, 48)
        dtype = typename(data.dtype)
        cells = [polars_item(data, j) for j in range(min(n, 4))]
    values = ", ".join(value(v, 48, compact=True) for v in cells)
    return name, join(dtype, values + (", …" if n > 4 else ""))


def memory(size):
    if size < 1024:
        return f"{size} B"
    for unit in ("KB", "MB", "GB", "TB", "PB", "EB"):
        size /= 1024
        if size < 1024:
            break
    return f"{size:.1f} {unit}"


def item(i, x, dtype=None):
    kind = typename(x) if dtype in (None, "object", "Object") else ""
    return str(i), join(kind, value(x, compact=dtype is not None))


def describe(x, opened):
    t = type(x)
    row = {"detail": typename(x)}
    size = preview = ""
    count = 0
    children = []
    if t is np.get("ndarray") or t is torch.get("Tensor"):
        size = " × ".join(f"{d:,}" for d in x.shape)
        numpy = t is np.get("ndarray")
        preview = x.dtype.name if numpy else str(x.dtype)
        if x.ndim:
            count = x.size if numpy else x.numel()
        if opened and count:
            nbytes = x.nbytes if numpy else count * x.element_size()
            children.append((labels["memory"], memory(nbytes)))
            if numpy and readable(x):
                children.extend(item(i, v, preview) for i, v in enumerate(islice(x.flat, 49)))
            elif not numpy and x.device.type == "cpu" and x.layout is torch.get("strided"):
                children.extend(item(i, tensor_item(x, i), preview) for i in range(min(count, 49)))
        if count:
            count += 1
    elif t is pd.get("DataFrame") or t is pl.get("DataFrame"):
        if t is pd.get("DataFrame") and not (safe_axis(x.index) and safe_axis(x.columns)):
            return row
        rows, cols = x.shape
        size = f"{rows:,} × {cols:,}"
        count = cols if rows else 0
        if opened:
            children = [column(x, i, rows) for i in range(min(count, 50))]
    elif t is pd.get("Series") or t is pl.get("Series") or known(t, indices):
        if t is pl.get("Series"):
            preview = typename(x.dtype)
        elif not safe_axis(x.index if t is pd.get("Series") else x):
            return row
        elif known(t, (pd.get("RangeIndex"), pd.get("MultiIndex"))):
            preview = x.dtype.name
        else:
            data = x._values
            if not readable(data):
                return row
            preview = pandas_dtype(data)
        count = len(x)
        size = f"{count:,}"
        for i in range(min(count, 50) if opened else 0):
            if t is pd.get("Series"):
                children.append(item(label(index_item(x.index, i)), cell(data, i), preview))
            elif t is pl.get("Series"):
                children.append(item(i, polars_item(x, i), preview))
            else:
                children.append(item(i, index_item(x, i), preview))
    else:
        preview = value(x, preview=True)
        if known(t, containers):
            count = len(x)
            size = f"{count:,}"
            if opened:
                pairs = dict.items(x) if known(t, mappings) else enumerate(x)
                children = [item(value(k, 48), v) for k, v in islice(pairs, 50)]
        elif t is str and preview.endswith("…"):
            size = f"{len(x):,}"
            count = (len(x) + 63) // 64
            if opened:
                children = [(repr(x[i:i + 64])[1:-1], "") for i in range(0, min(len(x), 3200), 64)]
        elif t is bytes or t is bytearray:
            size = f"{len(x):,}"
    row["detail"] = join(row["detail"], clip(size, 96), preview)
    if count:
        row["expandable"] = True
        if opened:
            if count > len(children):
                children.append((labels["more"].format(count=f"{count - len(children):,}"), ""))
            row["children"] = [(clip(s, 96), clip(d, 96)) for s, d in children]
    return row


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
            row = describe(x, token in targets)
        except Exception:
            row = {"detail": typename(x)}
        row["name"] = token
        rows.append(row)
        if len(rows) == 500:
            break
    return {"total": total, "matched": len(names), "rows": rows}


# IPython 在 text/plain 中返回字符串的 Python 字面量。
result = json.dumps(collect(), separators=(",", ":")).replace("'", r"\u0027")
del snapshot
