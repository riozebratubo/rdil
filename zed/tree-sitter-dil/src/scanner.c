// External scanner for tree-sitter-dil.
//
// RAW_CONTENT -- the body of `native { ... }` and `fragment { ... }`, which is
// Rust (rdil's natives) or GLSL, not DIL, up to but not including the closing brace.
// Mirrors rdilc's lexer: a brace inside a string, a character literal, a raw string
// or a comment does not end the block. (zed/'s copy counts C++, as dilc does.)
//
// SAME_LINE -- a zero-width token that exists only when the next thing is on
// the current line. `return` takes its value from the same line only (Parser::
// stmt in dil_parser.cpp), so a bare `return` at the end of a line never
// swallows the statement below it.

#include "tree_sitter/parser.h"

#include <stdbool.h>
#include <string.h>

enum TokenType { RAW_CONTENT, SAME_LINE };

void *tree_sitter_dil_external_scanner_create(void) { return NULL; }
void tree_sitter_dil_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_dil_external_scanner_serialize(void *payload, char *buffer)
{
  (void)payload;
  (void)buffer;
  return 0;
}
void tree_sitter_dil_external_scanner_deserialize(void *payload, const char *buffer,
                                                  unsigned length)
{
  (void)payload;
  (void)buffer;
  (void)length;
}

static void adv(TSLexer *l) { l->advance(l, false); }

static bool is_ident_char(int32_t c)
{
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_';
}

// A quoted string or character literal on one line; the opening quote is current.
static void skip_quoted(TSLexer *l, int32_t q)
{
  adv(l);
  while (!l->eof(l) && l->lookahead != q && l->lookahead != '\n')
  {
    if (l->lookahead == '\\')
      adv(l);
    if (!l->eof(l))
      adv(l);
  }
  if (l->lookahead == q)
    adv(l);
}

// rdil: a `native { }` body is Rust (DECISIONS.md D14), counted as rdilc's lexer counts it
// (Lexer::raw_block with NativeLang::Rust in rdilc/src/lexer.rs): strings may span
// lines, raw strings r"..", r#".."#, br and cr, byte and char literals, a quote that
// starts none of those (a lifetime, a label) alone, and block comments nest.
static bool scan_raw_content(TSLexer *l)
{
  while (l->lookahead == ' ' || l->lookahead == '\t' || l->lookahead == '\r' ||
         l->lookahead == '\n')
    l->advance(l, true);

  int  depth    = 0;
  bool consumed = false;
  // The identifier just before the current character, and the `#`s after it: a raw
  // string's r / br / cr and its hashes.
  char before[8] = {0};
  int  nbefore   = 0;
  int  hashes    = 0;

  while (!l->eof(l))
  {
    int32_t c = l->lookahead;

    if (c == '}' && depth == 0)
    {
      if (!consumed)
        return false;
      l->mark_end(l);
      l->result_symbol = RAW_CONTENT;
      return true;
    }

    consumed = true;

    if (c == '/')
    {
      adv(l);
      if (l->lookahead == '/')
      {
        while (!l->eof(l) && l->lookahead != '\n')
          adv(l);
      }
      else if (l->lookahead == '*')
      {
        adv(l);
        int nest = 1;
        while (!l->eof(l) && nest > 0)
        {
          if (l->lookahead == '*')
          {
            adv(l);
            if (l->lookahead == '/')
            {
              adv(l);
              nest--;
            }
          }
          else if (l->lookahead == '/')
          {
            adv(l);
            if (l->lookahead == '*')
            {
              adv(l);
              nest++;
            }
          }
          else
            adv(l);
        }
      }
      nbefore = 0;
      hashes  = 0;
      continue;
    }

    if (c == '"')
    {
      bool raw = nbefore > 0 && (strcmp(before, "r") == 0 || strcmp(before, "br") == 0 ||
                                 strcmp(before, "cr") == 0);
      adv(l);
      if (raw)
      {
        // "### closes it
        while (!l->eof(l))
        {
          if (l->lookahead == '"')
          {
            adv(l);
            int k = 0;
            while (k < hashes && l->lookahead == '#')
            {
              adv(l);
              k++;
            }
            if (k == hashes)
              break;
          }
          else
            adv(l);
        }
      }
      else
      {
        while (!l->eof(l) && l->lookahead != '"')
        {
          if (l->lookahead == '\\')
            adv(l);
          if (!l->eof(l))
            adv(l);
        }
        if (l->lookahead == '"')
          adv(l);
      }
      nbefore = 0;
      hashes  = 0;
      continue;
    }

    if (c == '\'' && (nbefore == 0 || strcmp(before, "b") == 0) && hashes == 0)
    {
      adv(l);
      if (l->lookahead == '\\')
      {
        // '\n', '\u{..}': to the closing quote on this line
        adv(l);
        if (!l->eof(l))
          adv(l);
        while (!l->eof(l) && l->lookahead != '\'' && l->lookahead != '\n')
          adv(l);
        if (l->lookahead == '\'')
          adv(l);
      }
      else if (l->lookahead != '\'' && l->lookahead != '\n' && !l->eof(l))
      {
        int32_t first = l->lookahead;
        adv(l);
        if (l->lookahead == '\'')
          adv(l);   // a char literal
        else if (!is_ident_char(first))
        {
          // not a lifetime either: count what was taken
          if (first == '{')
            depth++;
          else if (first == '}')
            depth--;
        }
        // else a lifetime or a label: 'a
      }
      nbefore = 0;
      hashes  = 0;
      continue;
    }

    if (c == '{')
      depth++;
    else if (c == '}')
      depth--;

    if (c == '#' && nbefore > 0)
      hashes++;
    else if (is_ident_char(c) && hashes == 0)
    {
      if (nbefore < 7)
      {
        before[nbefore++] = (char)c;
        before[nbefore]   = 0;
      }
    }
    else
    {
      nbefore = 0;
      hashes  = 0;
    }

    adv(l);
  }

  return false;   // never closed
}

bool tree_sitter_dil_external_scanner_scan(void *payload, TSLexer *l, const bool *valid)
{
  (void)payload;

  if (valid[SAME_LINE])
  {
    while (l->lookahead == ' ' || l->lookahead == '\t' || l->lookahead == '\r')
      l->advance(l, true);
    if (l->lookahead == '\n' || l->lookahead == '}' || l->lookahead == ';' || l->eof(l))
      return false;
    // A trailing comment ends the line's content, and one lookahead cannot
    // tell `//` from a regex literal, so a `/` is taken as the comment.
    if (l->lookahead == '/')
      return false;
    l->result_symbol = SAME_LINE;
    return true;
  }

  if (valid[RAW_CONTENT])
    return scan_raw_content(l);

  return false;
}
