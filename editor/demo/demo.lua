-- The editor demonstration in a real Neovim with the native Gaucho language server (demo.sh runs it): the hole
-- reported as the file opens, its fill offered as a code action, a fill computed before an edit refused, the fresh
-- fill applied, the file clean and saved. demo.sh then builds and runs the saved file.
local buf = vim.api.nvim_get_current_buf()
local function say(s) io.stdout:write(s .. "\n") end
local fails = 0
local function check(what, ok) say((ok and "ok    " or "WRONG ") .. what); if not ok then fails = fails + 1 end end

local client
vim.wait(30000, function() client = vim.lsp.get_clients({ bufnr = buf, name = "gaucho" })[1]; return client ~= nil end)
check("the native server attached to " .. vim.fn.expand("%:t"), client ~= nil)
if not client then vim.cmd("cquit 1") end

local function hole()
  for i, l in ipairs(vim.api.nvim_buf_get_lines(buf, 0, -1, false)) do
    local c = l:find("?h", 1, true)
    if c then return i - 1, c - 1 end
  end
end
local hl, hc = hole()
vim.wait(120000, function() return #vim.diagnostic.get(buf) > 0 end)
local d = vim.diagnostic.get(buf)[1]
check("the hole is reported where it stands", d ~= nil and d.lnum == hl and d.col == hc)
if d then say("  line " .. (d.lnum + 1) .. ": " .. vim.split(d.message, "\n")[1]) end

local function actions()
  local l, c = hole()
  if not l then return {} end
  local at = { line = l, character = c + 1 }
  local r = client:request_sync("textDocument/codeAction", { textDocument = { uri = vim.uri_from_bufnr(buf) }, range = { start = at, ["end"] = at }, context = { diagnostics = {} } }, 300000, buf)
  return r and r.result or {}
end
local function pick(list)
  for _, a in ipairs(list) do if a.title == "Fill with bind (map showNat fetch) save" then return a end end
end

local first = actions()
for _, a in ipairs(first) do say("  offered: " .. a.title) end
local old = pick(first)
check("code action: Fill with bind (map showNat fetch) save", old ~= nil and old.edit ~= nil)

-- A line typed after the fill was offered; the old fill must not land.
vim.api.nvim_buf_set_lines(buf, 0, 0, false, { "-- a line typed after the fill was offered" })
vim.wait(1500, function() return false end)
local before = table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
local ok, why = true, nil
if old then ok, why = pcall(vim.lsp.util.apply_workspace_edit, old.edit, client.offset_encoding) end
if why then say("  " .. vim.split(tostring(why), "\n")[1]:gsub("^.-refused", "refused")) end
local after = table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
check("the fill offered before the edit is refused, the buffer untouched", not ok and before == after and after:find("?h", 1, true) ~= nil)
vim.api.nvim_buf_set_lines(buf, 0, 1, false, {})
vim.wait(1500, function() return false end)

local fresh = pick(actions())
if fresh then vim.lsp.util.apply_workspace_edit(fresh.edit, client.offset_encoding) end
local filled = vim.api.nvim_buf_get_lines(buf, hl, hl + 1, false)[1]
say("  " .. filled)
check("the fresh fill applied", filled == "step = bind (map showNat fetch) save")
vim.wait(120000, function() return #vim.diagnostic.get(buf) == 0 end)
check("no problems left after the fill", #vim.diagnostic.get(buf) == 0)
vim.cmd.write()

say(fails == 0 and "editor: all as expected" or (fails .. " differ"))
vim.cmd(fails == 0 and "qall!" or "cquit 1")
