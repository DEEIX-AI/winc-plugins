# 列出主机上程序存在的内核规范，以及装有 ipykernel 的 Python 环境。notebook 所在的文件夹在 $d 中。
specs() {
  for j in "$1"/*/kernel.json; do
    [ -f "$j" ] || continue
    p=$(tr -d '\n' <"$j" | sed -n 's/.*"argv"[^[]*\[[^"]*"\([^"]*\)".*/\1/p')
    case $p in /*) [ -x "$p" ] || continue ;; esac
    j=${j%/kernel.json}
    printf '\n@@WINC@@spec\n%s\n%s\n' "${j##*/}" "$j"
    cat "$j/kernel.json"
  done
}
found() { printf '\n@@WINC@@python\n%s\n%s\n%s\n%s\n' "$1" "$2" "$3" "$4"; }
env() {
  for i in "$3"/lib/python3*/site-packages/ipykernel; do
    [ -d "$i" ] && [ -x "$3/bin/python" ] || continue
    found "$1" "$2" "$3/bin/python" "$(cd -P -- "$3" && pwd -P)"
    return
  done
}
p=$(command -v python3)
[ "$(uname)$p" != Darwin/usr/bin/python3 ] || xcode-select -p >/dev/null 2>&1 || p=
if [ -n "$p" ]; then
  r=$("$p" -I -c 'import sys, importlib.util as u; print(sys.prefix); print(u.find_spec("ipykernel") is not None)' 2>/dev/null)
  prefix=${r%%
*}
  case $r in *True) found python3 'Python 3 (ipykernel)' "$p" "$(cd -P -- "$prefix" && pwd -P)" ;; esac
fi
winc_store=$HOME/.local/state/winc-plugins/python-environments
winc_tab=$(printf '\t')
winc_here=$d
winc_sel=
winc_best=0
if [ -f "$winc_store" ]; then
  while IFS=$winc_tab read -r winc_root winc_py || [ -n "$winc_root" ]; do
    case $winc_here/ in
      "$winc_root"/*)
        if [ "${#winc_root}" -gt "$winc_best" ]; then
          winc_best=${#winc_root}
          winc_sel=$winc_py
        fi
        ;;
    esac
  done < "$winc_store"
fi
if [ -n "$winc_sel" ] && [ -x "$winc_sel" ]; then
  winc_r=$("$winc_sel" -I -c 'import sys, importlib.util as u; print(sys.prefix); print(u.find_spec("ipykernel") is not None)' 2>/dev/null)
  winc_prefix=${winc_r%%
*}
  case $winc_r in
    *True)
      winc_real=$(cd -P -- "$winc_prefix" && pwd -P)
      printf '\n@@WINC@@prefer\n%s\n%s\n' "$winc_sel" "$winc_real"
      found winc-selected 'Python 3 (winc.python)' "$winc_sel" "$winc_real"
      ;;
  esac
fi
IFS=:
for i in $JUPYTER_PATH; do [ -n "$i" ] && specs "$i/kernels"; done
unset IFS
if [ -n "$JUPYTER_DATA_DIR" ]; then specs "$JUPYTER_DATA_DIR/kernels"
elif [ "$(uname)" = Darwin ]; then specs "$HOME/Library/Jupyter/kernels"
else specs "${XDG_DATA_HOME:-$HOME/.local/share}/jupyter/kernels"
fi
for i in "$prefix" "$VIRTUAL_ENV" "$CONDA_PREFIX" /usr/local /usr; do
  [ -n "$i" ] && specs "$i/share/jupyter/kernels"
done
n=0
while [ "$n" -lt 4 ]; do
  for i in .venv venv .env env; do
    if [ "$n" = 0 ]; then t=$i; else t=${d##*/}/$i; fi
    env "venv-$n-$i" "Python ($t)" "$d/$i"
  done
  [ "$d" != / ] || break
  d=${d%/*}
  d=${d:-/}
  n=$((n + 1))
done
for i in "$VIRTUAL_ENV" "$CONDA_PREFIX"; do
  [ -n "$i" ] && env "active-${i##*/}" "Python (${i##*/})" "$i"
done
for i in "$HOME/miniconda3" "$HOME/anaconda3" "$HOME/miniforge3" "$HOME/mambaforge" "$HOME/.conda" \
  /opt/conda /opt/miniconda3 /opt/anaconda3 /opt/homebrew/Caskroom/miniconda/base \
  /opt/homebrew/Caskroom/miniforge/base; do
  env "conda-${i##*/}" "Python (conda: ${i##*/})" "$i"
  for j in "$i"/envs/*; do env "conda-${j##*/}" "Python (conda: ${j##*/})" "$j"; done
done
for i in "$HOME"/.pyenv/versions/*; do env "pyenv-${i##*/}" "Python (pyenv: ${i##*/})" "$i"; done
printf '\n@@WINC@@end\n'
