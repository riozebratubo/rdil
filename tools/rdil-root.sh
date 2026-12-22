# Which rdil checkout builds an app, for the build scripts (RDIL_VERSIONS.md, "Which rdil checkout
# builds an app"). Source it. The first of:
#   1. --rdil-root <dir> on the command line;
#   2. RDIL_ROOT in the environment;
#   3. rdil-root.txt, the nearest at or above the app's folder: its first line that is neither empty
#      nor a # comment names the folder, relative to the file's own folder, or full;
#   4. the checkout whose script runs.

# An rdil checkout: rust-toolchain.toml, rdilc/Cargo.toml and crates/rdil/Cargo.toml.
rdil_is_checkout() { [ -f "$1/rust-toolchain.toml" ] && [ -f "$1/rdilc/Cargo.toml" ] && [ -f "$1/crates/rdil/Cargo.toml" ]; }

# The nearest rdil-root.txt at or above the folder $1: prints "<folder it names><TAB><the file>";
# status 1 when there is none, 2 when it names nothing.
rdil_root_file() {
    local d line
    d="$(cd "$1" 2>/dev/null && pwd)" || return 1
    while :; do
        if [ -f "$d/rdil-root.txt" ]; then
            line="$(sed -e 's/\r$//' -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' "$d/rdil-root.txt" | grep -v -e '^#' -e '^$' | head -n 1 || true)"
            [ -n "$line" ] || { echo "$d/rdil-root.txt names no folder" >&2; return 2; }
            case "$line" in /*|[A-Za-z]:*) ;; *) line="$d/$line" ;; esac
            printf '%s\t%s\n' "$line" "$d/rdil-root.txt"
            return 0
        fi
        [ "$d" = / ] && return 1
        d="$(dirname "$d")"
    done
}

# resolve_rdil_root <--rdil-root or ''> <app folder or ''> <this checkout>: prints the checkout,
# or says why not and fails.
resolve_rdil_root() {
    local path='' from='' r st
    if [ -n "$1" ]; then
        path="$1" from=--rdil-root
    elif [ -n "${RDIL_ROOT:-}" ]; then
        path="$RDIL_ROOT" from=RDIL_ROOT
    elif [ -n "$2" ] && [ -d "$2" ]; then
        st=0; r="$(rdil_root_file "$2")" || st=$?
        [ "$st" = 2 ] && return 1
        [ "$st" = 0 ] && { path="${r%%$'\t'*}"; from="${r#*$'\t'}"; }
    fi
    if [ -z "$path" ]; then (cd "$3" && pwd); return 0; fi
    local full
    full="$(cd "$path" 2>/dev/null && pwd)" && rdil_is_checkout "$full" || {
        echo "$from names $path, which is not an rdil checkout (no rust-toolchain.toml, rdilc/Cargo.toml and crates/rdil/Cargo.toml in it)" >&2
        return 1
    }
    echo "$full"
}

# without_rdil_root <args...>: prints the arguments, NUL-separated, without --rdil-root and its value.
without_rdil_root() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --rdil-root) shift 2 || shift ;;
            --rdil-root=*) shift ;;
            *) printf '%s\0' "$1"; shift ;;
        esac
    done
}
