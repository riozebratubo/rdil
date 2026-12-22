<#
.SYNOPSIS
    Rdilc refuses a bad .nav, or a Navigator / route call that
    does not fit the app, and says something useful about it (DIL's
    tests\controls-nav\nav-error-test.ps1, case for case).

.DESCRIPTION
    Each case is a tiny .nav (and, for the Navigator's checks, a .dil written
    against it) under build\rdil-nav-error-test, compiled with rdilc (built
    first unless -NoBuild); the case passes when rdilc exits non-zero with a
    message containing the phrase. The good case at the end must compile.

.EXAMPLE
    .\tests\controls-nav\nav-error-test.ps1
    .\tests\controls-nav\nav-error-test.ps1 -Show      # every message, for reading
#>
[CmdletBinding()]
param([switch] $Quiet, [switch] $Show, [switch] $NoBuild, [string] $Dilc = '', [string] $Work = '')

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$root = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$work = if ($Work) { $Work } else { Join-Path $root 'build\rdil-nav-error-test' }
$dilc = if ($Dilc) { $Dilc } else { Join-Path $rust 'target\debug\rdilc.exe' }
$controls = Join-Path $rust 'controls'
New-Item -ItemType Directory -Force -Path $work | Out-Null
if (-not $NoBuild) {
    Push-Location $rust
    $ErrorActionPreference = 'Continue'
    cargo build -q -p rdilc 2>&1 | Out-Host
    $ErrorActionPreference = 'Stop'
    Pop-Location
}
if (-not (Test-Path $dilc)) { throw "no rdilc at $dilc" }

$goodNav = @'
routes Nav
route settings()          -> SettingsPage
route book(bookId: int)   -> BookPage   path "book/{bookId}"
'@

$pages = @'
SettingsPage : Page { }
BookPage : Page { property int bookId: 0 }
NeedsSlug : Page { required property string slug }
Fixed : Page { readonly property int n: 0 }
'@

# name, want, nav, dil (empty: the .nav alone is compiled)
$cases = @(
    @{ name = 'no-header'; want = 'starts with `routes <Name>`'; nav = "route a() -> P" },
    # dilc review 2026-10-19 RN-3: said at the parameter, before sema.
    @{ name = 'bad-type'; want = "which is no enum or struct the .nav's imports declare"; nav = "routes Nav`nroute a(x: Foo) -> P" },
    @{ name = 'map-type'; want = "'map' is not one"; nav = "routes Nav`nroute a(x: map) -> P" },
    @{ name = 'default-in-segment'; want = 'goes in the query part'; nav = "routes Nav`nroute a(x: int = 1) -> P path `"a/{x}`"" },
    @{ name = 'list-in-segment'; want = 'put it in the query part'; nav = "routes Nav`nroute a(x: list<int>) -> P path `"a/{x}`"" },
    @{ name = 'query-not-item'; want = 'a query item is'; nav = "routes Nav`nroute a(x: int) -> P path `"a?x`"" },
    @{ name = 'query-unknown'; want = "the query's {y} names no parameter"; nav = "routes Nav`nroute a(x: int) -> P path `"a/{x}?k={y}`"" },
    @{ name = 'query-key-twice'; want = "is there twice"; nav = "routes Nav`nroute a(x: int, y: int) -> P path `"a?k={x}&k={y}`"" },
    @{ name = 'default-before-plain'; want = 'needs one too'; nav = "routes Nav`nroute a(x: int = 1, y: int) -> P" },
    # dilc review pass 2, 2026-10-18: a default literal is checked against the
    # parameter's type; unchecked it reached the generated C++ (`std::string
    # a0_ = 5;`) or truncated silently.
    @{ name = 'default-int-fraction'; want = 'is not a whole number'; nav = "routes Nav`nroute a(x: int = 1.5) -> P" },
    @{ name = 'default-int-overflow'; want = 'does not fit one'; nav = "routes Nav`nroute a(z: int = 99999999999) -> P" },
    @{ name = 'default-bool-number'; want = "'y' is declared bool"; nav = "routes Nav`nroute a(y: bool = 1) -> P" },
    @{ name = 'default-string-number'; want = "'s' is declared string"; nav = "routes Nav`nroute a(s: string = 5) -> P" },
    @{ name = 'default-color-number'; want = "'k' is declared color"; nav = "routes Nav`nroute a(k: color = 42) -> P" },
    @{ name = 'default-color-bad'; want = 'is not one'; nav = "routes Nav`nroute a(k: color = `"red`") -> P" },
    @{ name = 'default-enum-other'; want = 'the default names Other'; nav = "routes Nav`nroute a(m: Mood = Other.Calm) -> P" },
    @{ name = 'default-int-true'; want = "'x' is declared int"; nav = "routes Nav`nroute a(x: int = true) -> P" },
    @{ name = 'default-int-struct'; want = "'x' is declared int"; nav = "routes Nav`nroute a(x: int = {}) -> P" },
    @{ name = 'in-suffix'; want = 'ends in _in'; nav = "routes Nav`nroute book_in() -> P" },
    @{ name = 'over-unknown'; want = 'which is no route'; nav = "routes Nav`nroute a() -> P popup over zz" },
    @{ name = 'over-missing-param'; want = "which takes 'id'"; nav = "routes Nav`nroute b(id: int) -> P`nroute a() -> Q popup over b" },
    # dilc review 2026-10-18: a same-name parameter of another type used to slip
    # through a defaulted base parameter into a wrong-typed generated call.
    @{ name = 'over-type-mismatch'; want = 'of different types'; nav = "routes Nav`nroute b(id: int = 0) -> P`nroute a(id: string) -> Q popup over b path `"a/{id}`"" },
    # 2026-10-19: `reload` / `keep` -- for pages on a stack, one per route.
    @{ name = 'reload-on-popup'; want = 'are for pages on a stack'; nav = "routes Nav`nroute a() -> P popup reload" },
    @{ name = 'reload-and-keep'; want = 'one of `reload` or `keep` per route'; nav = "routes Nav`nroute a() -> P reload keep" },
    @{ name = 'reload-with-path'; want = ''; nav = "routes Nav`nroute a(x: int) -> P keep path `"a/{x}`"" },
    # dilc review 2026-10-18: `replay` collides with the generated dilnav_replay.
    @{ name = 'route-named-replay'; want = 'what the table itself has'; nav = "routes Nav`nroute replay() -> P" },
    # dilc review 2026-10-18: a string hole takes everything, so the later route
    # of the same length can never match.
    @{ name = 'dead-route-shadowed'; want = 'can never be reached'; nav = "routes Nav`nroute any(x: string) -> P path `"{x}`"`nroute help() -> Q path `"help`"" },
    # dilc review pass 2, 2026-10-18: a required query key makes the earlier
    # route fallible -- a link without it falls through -- so the later route
    # IS reachable and must compile.
    @{ name = 'dead-route-required-query'; want = ''; nav = "routes Nav`nroute detail(id: string, tab: string) -> P path `"item/{id}?tab={tab}`"`nroute edit() -> Q path `"item/edit`"" },
    # dilc review pass 2, 2026-10-18: empty string-hole values travel as a bare
    # '%' ("a/%/%"); the lowered Url()/open() must still go through the .dil
    # front end whole.
    @{ name = 'url-empty-holes'; want = ''; nav = "routes Nav`nroute lead(x: string) -> P path `"{x}/end`"`nroute pair(x: string, y: string) -> Q path `"a/{x}/{y}`"" },
    @{ name = 'list-of-real'; want = 'list<int> or list<string>'; nav = "routes Nav`nroute a(x: list<real>) -> P" },
    @{ name = 'duplicate-route'; want = "two routes are called 'a'"; nav = "routes Nav`nroute a() -> P`nroute a() -> Q" },
    @{ name = 'reserved-name'; want = 'what the table itself has'; nav = "routes Nav`nroute back() -> P" },
    @{ name = 'url-suffix'; want = 'ends in Url'; nav = "routes Nav`nroute bookUrl() -> P" },
    @{ name = 'push-suffix'; want = 'ends in _push'; nav = "routes Nav`nroute book_push() -> P" },
    @{ name = 'hole-unknown'; want = 'names no parameter'; nav = "routes Nav`nroute a(x: int) -> P path `"a/{y}`"" },
    @{ name = 'param-not-in-path'; want = 'is not in the path'; nav = "routes Nav`nroute a(x: int, y: int) -> P path `"a/{x}`"" },
    @{ name = 'list-in-path'; want = 'no place in a path'; nav = "routes Nav`nroute a(x: list<int>) -> P path `"a/{x}`"" },
    # dilc review 2026-10-19 (user decision): the shape is type-aware -- an int
    # hole only takes an int segment, so int-then-string is legal; two holes
    # of one type still collide, and a real hole swallows a later int one.
    @{ name = 'same-shape'; want = 'same path shape'; nav = "routes Nav`nroute a(x: int) -> P path `"b/{x}`"`nroute c(y: int) -> Q path `"b/{y}`"" },
    @{ name = 'same-shape-int-then-string'; want = ''; nav = "routes Nav`nroute a(x: int) -> P path `"b/{x}`"`nroute c(y: string) -> Q path `"b/{y}`"" },
    @{ name = 'dead-route-real-over-int'; want = 'can never be reached'; nav = "routes Nav`nroute a(x: real) -> P path `"b/{x}`"`nroute c(y: int) -> Q path `"b/{y}`"" },
    # dilc review 2026-10-19 RN-15: popup / reload|keep / path in any order.
    @{ name = 'reload-after-path'; want = ''; nav = "routes Nav`nroute a(x: int) -> P path `"a/{x}`" reload" },
    @{ name = 'reload-before-popup'; want = 'are for pages on a stack'; nav = "routes Nav`nroute a() -> P reload popup" },
    @{ name = 'path-twice'; want = 'a route has one path'; nav = "routes Nav`nroute a() -> P path `"a`" path `"b`"" },
    # dilc review 2026-10-19 RN-3 / RN-4: enum and struct parameters against
    # the imported declarations (the types file is `types` below).
    @{ name = 'enum-default-unknown'; want = "Sort has no value 'Nope'"; types = $true; nav = "routes Nav`nimport `"types.dil`"`nroute a(s: Sort = Sort.Nope) -> P path `"a?s={s}`"" },
    @{ name = 'enum-default-braces'; want = "whose default is one of its values"; types = $true; nav = "routes Nav`nimport `"types.dil`"`nroute a(s: Sort = {}) -> P path `"a?s={s}`"" },
    @{ name = 'struct-default-member'; want = "a struct's default is {}"; types = $true; nav = "routes Nav`nimport `"types.dil`"`nroute a(f: Filter = Filter.X) -> P path `"a?f={f}`"" },
    @{ name = 'struct-in-segment'; want = "goes in the query part of its path"; types = $true; nav = "routes Nav`nimport `"types.dil`"`nroute a(f: Filter) -> P path `"a/{f}`"" },
    @{ name = 'enum-good'; want = ''; types = $true; nav = "routes Nav`nimport `"types.dil`"`nroute a(s: Sort = Sort.ByDate, f: Filter = {}) -> P path `"a?s={s}&f={f}`"" },
    # dilc review pass 2, 2026-10-19: an earlier route with a REQUIRED query
    # key is fallible, so an equal shape after it is reachable and compiles.
    @{ name = 'same-shape-required-query'; want = ''; nav = "routes Nav`nroute detail(id: string, tab: string) -> P path `"item/{id}?tab={tab}`"`nroute show(id: string) -> Q path `"item/{id}`"" },
    @{ name = 'bad-literal'; want = 'literals are letters'; nav = "routes Nav`nroute a() -> P path `"a b`"" },
    @{ name = 'hole-twice'; want = 'is in the path twice'; nav = "routes Nav`nroute a(x: int) -> P path `"{x}/{x}`"" },
    @{ name = 'duplicate-param'; want = 'has two parameters'; nav = "routes Nav`nroute a(x: int, x: int) -> P" },
    @{ name = 'param-name'; want = "cannot be a parameter's name"; nav = "routes Nav`nroute a(mode: int) -> P" },
    @{ name = 'no-arrow'; want = 'and the page it shows'; nav = "routes Nav`nroute a() P" },
    @{ name = 'two-tables'; want = 'one `routes` line per .nav'; nav = "routes Nav`nroutes Other" },

    # The Navigator, against the app's components.
    @{ name = 'no-routes'; want = 'says which routes it serves'; nav = $goodNav; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { stack: stack } }
'@ },
    @{ name = 'unknown-table'; want = 'no .nav declares `routes Other`'; nav = $goodNav; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Other; stack: stack } }
'@ },
    @{ name = 'no-stack'; want = 'names the stack its routes go on'; nav = $goodNav; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav } }
'@ },
    @{ name = 'stack-not-stackview'; want = "a Navigator's routes go on a StackView"; nav = $goodNav; dil = @'
Shell : Item { Item { id: stack } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'stack-missing'; want = 'is no element of Shell'; nav = $goodNav; dil = @'
Shell : Item { Navigator { routes: Nav; stack: nowhere } }
'@ },
    @{ name = 'target-unknown'; want = 'not a component Shell can see'; nav = "routes Nav`nroute a() -> Nowhere"; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'param-no-prop'; want = 'has no property of that name'; nav = "routes Nav`nroute book(id: int) -> BookPage"; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'param-type'; want = "passes 'bookId' as string, but BookPage.bookId is int"; nav = "routes Nav`nroute book(bookId: string) -> BookPage"; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'readonly-prop'; want = 'Fixed.n is readonly'; nav = "routes Nav`nroute f(n: int) -> Fixed"; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'required-uncovered'; want = "required property 'slug'"; nav = "routes Nav`nroute a() -> NeedsSlug"; dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'two-held'; want = 'two BookPage pages are written'; nav = $goodNav; dil = @'
Shell : Item { StackView { id: stack; Page { } BookPage { } BookPage { } } Navigator { routes: Nav; stack: stack } }
'@ },
    # dilc review 2026-10-19 (user decision): a page DERIVED from the target,
    # written in the stack, holds the route (found by ancestry) -- and two of
    # them are as ambiguous as two of the target itself.
    @{ name = 'derived-held'; want = ''; nav = $goodNav; okWant = '(a MyBook)'; flags = @('--nav-notes'); dil = @'
MyBook : BookPage { }
Shell : Item { StackView { id: stack; Page { } MyBook { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'derived-held-two'; want = 'two pages derived from BookPage'; nav = $goodNav; dil = @'
MyBook : BookPage { }
OtherBook : BookPage { }
Shell : Item { StackView { id: stack; Page { } MyBook { } OtherBook { } } Navigator { routes: Nav; stack: stack } }
'@ },
    # dilc review 2026-10-19: the per-route notes are quiet unless asked for.
    @{ name = 'notes-quiet'; want = ''; nav = $goodNav; notWant = 'held by'; dil = @'
Shell : Item { StackView { id: stack; Page { } SettingsPage { } } Navigator { routes: Nav; stack: stack } }
'@ },
    @{ name = 'notes-asked'; want = ''; nav = $goodNav; okWant = 'route settings -> SettingsPage: held by'; flags = @('--nav-notes'); dil = @'
Shell : Item { StackView { id: stack; Page { } SettingsPage { } } Navigator { routes: Nav; stack: stack } }
'@ },
    # dilc review 2026-10-19 RN-17: an explicit keep/reload with no held page says so.
    @{ name = 'notes-inert-keep'; want = ''; nav = "routes Nav`nroute settings() -> SettingsPage keep"; okWant = 'does nothing: no page is held'; flags = @('--nav-notes'); dil = @'
Shell : Item { StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack } }
'@ },
    # dilc review 2026-10-19 RN-7 (user decision): the .nav imports a file that
    # declares the routes' types AND calls the table -- a routed screen. The
    # .nav, that file and a shell importing it all compile.
    @{ name = 'routed-screen'; want = ''; navToo = $true; pagesToo = $true;
       nav = "routes Nav`nimport `"pages.dil`"`nroute sorted(s: Sort) -> SortPage path `"sorted/{s}`"`nroute book(bookId: int) -> BookPage";
       pages = @'
enum Sort { ByTitle, ByDate }
SortPage : Page { property Sort s: Sort.ByTitle; function g() -> bool { return Nav.back() } }
BookPage : Page { property int bookId: 0; function h() { Nav.sorted(Sort.ByDate) } }
'@; dil = @'
Shell : Item { StackView { id: stack; Page { } BookPage { } } Navigator { routes: Nav; stack: stack }
    function f() { Nav.sorted(Sort.ByDate); Nav.book(2) } }
'@ },
    @{ name = 'placeof-not-id'; want = 'returns one of the stacks by its id'; nav = $goodNav; dil = @'
Shell : Item {
    StackView { id: stack; Page { } }
    Navigator { routes: Nav; stack: stack
        function placeOf(route: Nav.Route) -> element { return stack.currentItem } }
}
'@ },
    @{ name = 'two-navigators'; want = 'a component holds one Navigator'; nav = $goodNav; dil = @'
Shell : Item {
    StackView { id: stack; Page { } }
    Navigator { routes: Nav; stack: stack }
    Navigator { routes: Nav; stack: stack }
}
'@ },
    @{ name = 'reload-not-literal'; want = 'what reopening a page does'; nav = $goodNav; dil = @'
Shell : Item { property bool p: true
    StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack; reload: p } }
'@ },
    @{ name = 'persist-not-literal'; want = 'true or false as written'; nav = $goodNav; dil = @'
Shell : Item { property bool p: true
    StackView { id: stack; Page { } } Navigator { routes: Nav; stack: stack; persist: p } }
'@ },

    # Route calls, checked by the ordinary sema against the global.
    @{ name = 'call-wrong-type'; want = "takes bookId as int; a route's arguments are not converted"; nav = $goodNav; dil = @'
Shell : Item { function f() { Nav.book("42") } }
'@ },
    @{ name = 'call-misspelled'; want = "did you mean 'settings'"; nav = $goodNav; dil = @'
Shell : Item { function f() { Nav.setings() } }
'@ },
    @{ name = 'route-enum-misspelled'; want = 'NavRoute'; nav = $goodNav; dil = @'
Shell : Item { property bool b: Nav.current == Nav.Route.bok }
'@ },
    @{ name = 'call-from-binding'; want = 'binding'; nav = $goodNav; dil = @'
Shell : Item { property bool b: Nav.back() }
'@ },

    # dilc review pass 2, 2026-10-18: two managed stacks through placeOf -- the
    # deferred-route hold now carries the stack addresses and its own frame
    # count, and this shape must still compile whole.
    @{ name = 'two-stacks-defer'; want = ''; nav = $goodNav; dil = @'
Shell : Item {
    StackView { id: a; Page { } }
    StackView { id: b; Page { } }
    Navigator { routes: Nav; stack: a
        function placeOf(route: Nav.Route) -> element {
            if route == Nav.Route.book { return b }
            return a
        }
    }
}
'@ },

    # And the good case: it must compile.
    @{ name = 'good'; want = ''; nav = $goodNav; dil = @'
Shell : Item {
    property bool onBook: Nav.current == Nav.Route.book
    StackView { id: stack; Page { } SettingsPage { } }
    Navigator { routes: Nav; stack: stack }
    function f() { Nav.book(1); Nav.book.push(2); Nav.settings() }
}
'@ }
)

$passed = 0; $failed = 0
foreach ($c in $cases) {
    $dir = Join-Path $work $c.name
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $nav = Join-Path $dir 'app.nav'
    Set-Content -Path $nav -Value $c.nav -Encoding UTF8
    $ErrorActionPreference = 'Continue'
    if ($c.types) {
        Set-Content -Path (Join-Path $dir 'types.dil') -Value "enum Sort { ByTitle, ByDate }`nstruct Filter { from: int, tags: list<string> }" -Encoding UTF8
    }
    $flags = @(if ($c.flags) { $c.flags })
    $pre = @()
    $prc = 0
    if ($c.dil) {
        $pg = if ($c.pages) { $c.pages } else { $pages }
        Set-Content -Path (Join-Path $dir 'pages.dil') -Value $pg -Encoding UTF8
        if ($c.navToo) {
            $pre += & $dilc $nav -o $dir 2>&1
            $prc = $prc -bor $LASTEXITCODE
        }
        if ($c.pagesToo) {
            $pre += & $dilc (Join-Path $dir 'pages.dil') -o $dir --controls $controls --style material --routes $nav 2>&1
            $prc = $prc -bor $LASTEXITCODE
        }
        $src = "import `"pages.dil`"`n" + $c.dil
        $file = Join-Path $dir 'shell.dil'
        Set-Content -Path $file -Value $src -Encoding UTF8
        $out = & $dilc $file -o $dir --controls $controls --style material --routes $nav @flags 2>&1
    } else {
        $out = & $dilc $nav -o $dir @flags 2>&1
    }
    $rc = $LASTEXITCODE -bor $prc
    $ErrorActionPreference = 'Stop'
    $text = (@($pre) + @($out) | ForEach-Object { "$_" }) -join "`n"
    $ok = if ($c.want -eq '') { $rc -eq 0 } else { $rc -ne 0 -and $text.Contains($c.want) }
    if ($ok -and $c.okWant) { $ok = $text.Contains($c.okWant) }
    if ($ok -and $c.notWant) { $ok = -not $text.Contains($c.notWant) }
    if ($ok) { $passed++ } else { $failed++ }
    if (-not $Quiet -or -not $ok) {
        $mark = if ($ok) { 'PASS' } else { 'FAIL' }
        Write-Host ("{0}  {1}" -f $mark, $c.name)
        if (-not $ok -or $Show) { $text -split "`n" | Select-Object -First 6 | ForEach-Object { Write-Host "      $_" } }
    }
}
# dilc review 2026-10-19 RN-18: the lowered global is written beside the output
# as app.nav.dil (what a message about it names), and compiled to app_nav.rs.
$dir = Join-Path $work 'generated-overlay'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
Set-Content -Path (Join-Path $dir 'app.nav') -Value $goodNav -Encoding UTF8
$ErrorActionPreference = 'Continue'
& $dilc (Join-Path $dir 'app.nav') -o $dir 2>&1 | Out-Null
$ErrorActionPreference = 'Stop'
$rs = Join-Path $dir 'app_nav.rs'
$ok = (Test-Path (Join-Path $dir 'app.nav.dil')) -and (Test-Path $rs) -and
      ((Get-Content -Raw $rs) -match 'pub fn fn_book_url')
if ($ok) { $passed++ } else { $failed++; Write-Host 'FAIL  generated-overlay' }
if (-not $Quiet -and $ok) { Write-Host 'PASS  generated-overlay' }

Write-Host ("nav-error-test: {0} passed, {1} failed" -f $passed, $failed)
exit $failed
