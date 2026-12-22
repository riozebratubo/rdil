#include "dil/app/dil_app.h"
#include "dil/platform/dil_platform.h"

#include "mini.dil.h"
#include "mini_app.h"

int dil_main(dil::Application& app)
{
    app::state.where = dil::platform::files_dir();
    return app.run<ui::Mini>([](dil::Application&) { app::state.count += 0; });
}
