# Habits — the CREATING_AN_APP tutorial app

A habit tracker: tick off what you did today, keep streaks, look back over five
weeks. It is the app [`docs/CREATING_AN_APP.md`](../../docs/CREATING_AN_APP.md)
builds step by step; this folder is the finished result, and
DIL's `tools/docs-guides/creating-an-app/step1` … `step9` hold the app as it was at
the end of each step (copy one over this folder to build it).

```
CMakeLists.txt        dil_app(): the screens, the C++, ROUTES, QUERIES, REQUESTS, translations
main.cpp              opens the store, runs ui::HabitsApp
ui/habits.dil         the shell: home page, StackView, Navigator, quote, menu
ui/habit_row.dil      one row: required properties in, callbacks out
ui/habit_page.dil     one habit: streak cards, five weeks of days, rename, delete
ui/settings_page.dil  theme and language, kept with `persist`
ui/globals.dil        the contract: HabitInfo/DayCell rows, the Tracker global
ui/routes.nav         Nav.habit(id), Nav.settings()
src/days.*            day arithmetic and streaks: pure functions
src/habit_store.*     the habits, kept in SQLite; knows nothing of DIL
src/bridge.*          store -> Tracker properties and dil::VecModels; timers; the export worker
src/habits.qry        the schema and every statement
src/quotes.req        the quote of the day
i18n/                 habits.pot and pt_BR.po
tests/                DIL Test: tst_days.cpp, tst_habit_row.cpp, habit_row.test.dil
```

## Build and run

```powershell
.\build.ps1 samples\habits                      # -> out\habits.apk
.\build.ps1 samples\habits -Install             # ...and start it on the attached phone
.\tools\preview.ps1 -App samples\habits              # the same app on the desktop
.\build.ps1 samples\habits -Platform windows -Run
.\tests\dil-test.ps1 -Suites samples\habits\tests
```
