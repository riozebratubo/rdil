// DIL's side of the search parity check (run.ps1): made-up names and needles scored by
// dil/search, a line each. The Rust twin is crates/rdil-search/examples/search_dump.rs:
// the two make the same corpus from the same generator, so change them together.
#include "dil/search/dil_search.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include <algorithm>
#include <string>
#include <vector>

using dil::search::Options;
typedef std::vector<uint16_t> Text;

struct Rng
{
    uint32_t s;
    int below(int n)
    {
        s = s * 1103515245u + 12345u;
        return (int)((s >> 16) % (uint32_t)n);
    }
};

struct Name
{
    Text              text;
    std::vector<bool> starts;
    int               dot = 0;
    uint64_t          mask = 0;

    int      size() const { return (int)text.size(); }
    uint16_t at(int i) const { return text[(size_t)i]; }
    bool     word_start(int i) const { return starts[(size_t)i]; }
    int      stem() const { return dot; }
    uint64_t letters() const { return mask; }
};

// Few letters, so that needles match by chance too.
static const uint16_t kUnits[] = { 'a', 'b', 'c', 'd', 'e', 'a', 'b', '1', '2', ' ', ' ', '-', '.', '*', '?', 0xE9, 0x65E5 };
static const int      kUnitCount = 17;

static Name make_name(Rng& r)
{
    const int kind = r.below(40);
    const int len  = kind == 0 ? 0 : kind == 1 ? 480 + r.below(80) : 1 + r.below(kind < 10 ? 60 : 16);
    Name      n;
    for (int i = 0; i < len; ++i)
        n.text.push_back(kUnits[r.below(kUnitCount)]);
    for (int i = 0; i < len; ++i)
        n.starts.push_back(i == 0 || n.text[(size_t)i - 1] == ' ' || r.below(6) == 0);
    n.dot = len;
    for (int i = 1; i < len; ++i)
        if (n.text[(size_t)i] == '.')
            n.dot = i;
    n.mask = dil::search::letter_mask(n.text.data(), n.text.size());
    return n;
}

static Text make_needle(Rng& r, const Name& name)
{
    Text      t;
    const int len  = name.size();
    const int kind = len ? r.below(8) : 7;
    if (kind <= 1)   // a piece of it
    {
        const int from = r.below(len), n = 1 + r.below(std::min(len - from, 12));
        t.assign(name.text.begin() + from, name.text.begin() + from + n);
    }
    else if (kind == 2)   // all of it, or all but its extension
        t.assign(name.text.begin(), name.text.begin() + (r.below(2) ? len : name.dot));
    else if (kind <= 4)   // its letters, some skipped
    {
        const int keep = 1 + r.below(5);
        for (int i = 0; i < len; ++i)
            if (r.below(6) < keep && t.size() < 300)
                t.push_back(name.text[(size_t)i]);
    }
    else if (kind == 5)   // pieces of it, a space between
    {
        for (int w = 0, words = 1 + r.below(4); w < words; ++w)
        {
            const int from = r.below(len), n = 1 + r.below(std::min(len - from, 4));
            t.insert(t.end(), name.text.begin() + from, name.text.begin() + from + n);
            t.push_back(' ');
        }
        if (r.below(2))
            t.pop_back();
    }
    else if (kind == 6)   // a pattern of it
    {
        for (int i = 0; i < len; ++i)
        {
            const int c = r.below(8);
            if (c == 0)
                t.push_back('?');
            else if (c == 1)
            {
                t.push_back('*');
                i += r.below(5);
            }
            else
                t.push_back(name.text[(size_t)i]);
        }
    }
    else
        for (int i = 0, n = r.below(6); i < n; ++i)
            t.push_back(kUnits[r.below(kUnitCount)]);
    return t;
}

// 0 half of the time. (In two steps: C++ does not say which side of a * is worked out first.)
static int often_0(Rng& r, int n)
{
    const int on = r.below(2);
    return on * r.below(n);
}

// Both given sets as they are most of the time; else one with its rules and weights moved.
static Options make_options(Rng& r)
{
    Options o = r.below(2) ? Options::files() : Options::launcher();
    if (r.below(3))
        return o;
    o.wildcards          = r.below(2) != 0;
    o.words_any_order    = r.below(2) != 0;
    o.one_letter_at_word = r.below(2) != 0;
    o.stem               = r.below(2) != 0;
    o.letter_mask        = r.below(2) != 0;
    o.empty_score        = r.below(4);
    o.held               = 5000 + r.below(6000);
    o.at_start           = r.below(3000);
    o.whole              = r.below(3000);
    o.at_word            = often_0(r, 2000);
    o.ends_word          = often_0(r, 400);
    o.place_cost         = r.below(8);
    o.place_most         = r.below(300);
    o.rest_most          = r.below(400);
    o.pattern            = 1 + r.below(2000);
    o.pattern_len_most   = r.below(600);
    o.words_floor        = 5000 + r.below(6000);
    o.words_step         = 1 + r.below(80);
    o.words_span         = r.below(120);
    o.letter             = r.below(20);
    o.letter_at_word     = r.below(30);
    o.letter_beside      = r.below(40);
    o.letter_first       = r.below(20);
    o.gap_cost           = r.below(5);
    o.lead_cost          = r.below(5);
    o.lead_most          = r.below(40);
    o.strict_len         = r.below(5);
    o.order_add          = r.below(300);
    o.order_rest_most    = often_0(r, 150);
    o.order_rest_div     = 1 + r.below(6);
    o.order_bounded      = r.below(2) != 0;
    o.order_least        = 1 + r.below(10);
    o.order_most         = 50 + r.below(9000);
    o.first_way_past     = often_0(r, 60);
    return o;
}

static void put(const std::vector<int>& hits)
{
    for (int h : hits)
        printf(" %d", h);
}

int main(int argc, char** argv)
{
    const int count = argc > 1 ? atoi(argv[1]) : 200000;
    Rng       r     = { argc > 2 ? (uint32_t)strtoul(argv[2], nullptr, 10) : 1u };
    int       stale = 0;
    for (int i = 0; i < count; ++i)
    {
        const Name     name   = make_name(r);
        const Text     needle = make_needle(r, name);
        const Options  o      = make_options(r);
        const int      n      = (int)needle.size();
        std::vector<int> hits, found;
        const int      a  = dil::search::score(name, needle.data(), n, true, o);
        const int      b  = dil::search::score(name, needle.data(), n, false, o);
        const int      c  = dil::search::score(name, needle.data(), n, true, o, &hits);
        int            at = 99999;
        const int      d  = dil::search::find(name, needle.data(), n, true, o, &at, &found);
        const int      e  = dil::search::find(name, needle.data(), n, false, o);
        printf("%d %016llx\tscore %d %d %d\thits", i, (unsigned long long)name.mask, a, b, c);
        // A pattern that fails part of the way leaves the letters it had found in `hits` here;
        // rdil's leaves none. Of no match, so nothing shows them: counted, not printed.
        if (d == 0 && !hits.empty())
            ++stale;
        else
            put(hits);
        printf("\tfind %d %d %d", d, e, at);
        put(found);
        printf("\n");
    }
    fprintf(stderr, "%d patterns that did not match left letters in DIL's hits\n", stale);
    return 0;
}
