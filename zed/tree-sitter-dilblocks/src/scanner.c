// External scanner for tree-sitter-dilblocks: the body of `native { ... }`, which is
// C++, up to but not including the closing brace. The same scan as
// ../tree-sitter-dil/src/scanner.c (keep the two in step); .req and .qry have no
// `return` to need the SAME_LINE token.

#include "tree_sitter/parser.h"

#include <stdbool.h>
#include <string.h>

enum TokenType { RAW_CONTENT };

void *tree_sitter_dilblocks_external_scanner_create(void) { return NULL; }
void tree_sitter_dilblocks_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_dilblocks_external_scanner_serialize(void *payload, char *buffer)
{
  (void)payload;
  (void)buffer;
  return 0;
}
void tree_sitter_dilblocks_external_scanner_deserialize(void *payload, const char *buffer,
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

static bool scan_raw_content(TSLexer *l)
{
  while (l->lookahead == ' ' || l->lookahead == '\t' || l->lookahead == '\r' ||
         l->lookahead == '\n')
    l->advance(l, true);

  int  depth    = 0;
  bool consumed = false;
  // The identifier characters just before the current one, to tell a raw
  // string's R from a digit separator's number.
  char before[8] = {0};
  int  nbefore   = 0;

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
        while (!l->eof(l))
        {
          if (l->lookahead == '*')
          {
            adv(l);
            if (l->lookahead == '/')
            {
              adv(l);
              break;
            }
          }
          else
            adv(l);
        }
      }
      nbefore = 0;
      continue;
    }

    if (c == '"' || c == '\'')
    {
      bool raw = c == '"' && nbefore > 0 &&
                 (strcmp(before, "R") == 0 || strcmp(before, "u8R") == 0 ||
                  strcmp(before, "uR") == 0 || strcmp(before, "UR") == 0 ||
                  strcmp(before, "LR") == 0);
      if (raw)
      {
        adv(l);
        char delim[20];
        int  n = 0;
        while (!l->eof(l) && l->lookahead != '(' && n < 16)
        {
          delim[n++] = (char)l->lookahead;
          adv(l);
        }
        // )delim"
        while (!l->eof(l))
        {
          if (l->lookahead == ')')
          {
            adv(l);
            int k = 0;
            while (k < n && l->lookahead == (int32_t)delim[k])
            {
              adv(l);
              k++;
            }
            if (k == n && l->lookahead == '"')
            {
              adv(l);
              break;
            }
          }
          else
            adv(l);
        }
        nbefore = 0;
        continue;
      }
      if (c == '"' || nbefore == 0 || strcmp(before, "u8") == 0 || strcmp(before, "u") == 0 ||
          strcmp(before, "U") == 0 || strcmp(before, "L") == 0)
      {
        skip_quoted(l, c);
        nbefore = 0;
        continue;
      }
      // A digit separator, 1'000.
      adv(l);
      nbefore = 0;
      continue;
    }

    if (c == '{')
      depth++;
    else if (c == '}')
      depth--;

    if (is_ident_char(c))
    {
      if (nbefore < 7)
      {
        before[nbefore++] = (char)c;
        before[nbefore]   = 0;
      }
    }
    else
      nbefore = 0;

    adv(l);
  }

  return false;   // never closed
}

bool tree_sitter_dilblocks_external_scanner_scan(void *payload, TSLexer *l, const bool *valid)
{
  (void)payload;

  if (valid[RAW_CONTENT])
    return scan_raw_content(l);

  return false;
}
