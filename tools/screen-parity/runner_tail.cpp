int main()
{
    g_trace = getenv("SCREEN_DETAIL") != nullptr;
    // The faces a Text draws with, the same files in the Rust runner.
    {
        std::string dir = getenv("WINDIR") ? getenv("WINDIR") : "C:\\Windows";
        dir += "\\Fonts\\";
        dil::font::Face* regular = dil::font::load_file((dir + "arial.ttf").c_str());
        dil::font::register_face("Arial", 400, false, regular);
        dil::font::register_face("Arial", 700, false, dil::font::load_file((dir + "arialbd.ttf").c_str()));
        dil::font::register_face("Arial", 400, true, dil::font::load_file((dir + "ariali.ttf").c_str()));
        dil::font::set_default(regular, 16.0f);
        dil::font::set_default_family("Arial");
    }
    std::string line;
    while (std::getline(std::cin, line))
    {
        if (!line.empty() && line.back() == '\r')
            line.pop_back();
        if (line.size() >= 3 && (unsigned char)line[0] == 0xEF)
            line = line.substr(3);
        const size_t sp = line.find(' ');
        if (sp == std::string::npos)
            continue;
        const std::string name = line.substr(0, sp), path = line.substr(sp + 1);
        std::ifstream file(path);
        if (!file)
        {
            printf("%s unreadable\n", line.c_str());
            continue;
        }
        std::stringstream text_of;
        text_of << file.rdbuf();
        Hash R;
        if (run_screen(name, text_of.str(), R))
            printf("%s R %llu:%016llx\n", line.c_str(), (unsigned long long)R.n, (unsigned long long)R.h);
        else
            printf("%s no such screen\n", line.c_str());
        fflush(stdout);
    }
    return 0;
}
