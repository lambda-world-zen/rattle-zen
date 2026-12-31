-- The editor demonstration, driven in a real Neovim with gaucho lsp attached (demo.sh runs it):
-- the hole reported as you open the file, its fills offered as code actions, a fill computed before an
-- edit refused, the fresh fill applied and saved, the file compiled and run.
local buf = vim.api.nvim_get_current_buf()
local out = {}
local function say(s) table.insert(out, s); io.stdout:write(s .. "\n") end
local fails = 0
local function check(what, ok) say(what .. ": " .. (ok and "as expected" or "differs")); if not ok then fails = fails + 1 end end

local client
vim.wait(30000, function() client = vim.lsp.get_clients({ bufnr = buf, name = "gaucho" })[1]; return client ~= nil end)
check("gaucho lsp attached to " .. vim.fn.expand("%:t"), client ~= nil)
if not client then vim.cmd("cquit 1") end

vim.wait(60000, function() return #vim.diagnostic.get(buf) > 0 end)
local d = vim.diagnostic.get(buf)[1]
check("the hole is reported where it stands", d ~= nil and d.lnum == 8 and d.col == 7)
if d then say("  line " .. (d.lnum + 1) .. ": " .. vim.split(d.message, "\n")[1]) end

local function actions()
  local line = vim.api.nvim_buf_get_lines(buf, 0, -1, false)
  for i, l in ipairs(line) do
    local c = l:find("?h", 1, true)
    if c then
      local at = { line = i - 1, character = c - 1 }
      local r = client:request_sync("textDocument/codeAction", { textDocument = { uri = vim.uri_from_bufnr(buf) }, range = { start = at, ["end"] = at }, context = { diagnostics = {} } }, 300000, buf)
      return r and r.result or {}
    end
  end
  return {}
end
local function pick(list)
  for _, a in ipairs(list) do if a.title:find("save", 1, true) then return a end end
end

local first = actions()
for _, a in ipairs(first) do say("  offered: " .. a.title) end
local old = pick(first)
check("code action Fill ?h with bind (map showNat fetch) save", old ~= nil and old.title == "Fill ?h with bind (map showNat fetch) save")

-- Edit the buffer, then try the fill computed before the edit.
vim.api.nvim_buf_set_lines(buf, 0, 0, false, { "-- a line typed after the fill was offered" })
vim.wait(2000, function() return false end)
local before = table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
local r = old and client:request_sync("workspace/executeCommand", old.command, 60000, buf)
vim.wait(2000, function() return false end)
local after = table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
if r and r.err then say("  refused: " .. r.err.message) end
check("the fill offered before the edit is refused, the buffer untouched", r ~= nil and r.err ~= nil and before == after and after:find("?h", 1, true) ~= nil)
vim.api.nvim_buf_set_lines(buf, 0, 1, false, {})

local again = actions()
say("  offered again: " .. #again)
local fresh = pick(again)
if fresh then client:request_sync("workspace/executeCommand", fresh.command, 60000, buf) end
vim.wait(10000, function() return not vim.api.nvim_buf_get_lines(buf, 8, 9, false)[1]:find("?h", 1, true) end)
local filled = vim.api.nvim_buf_get_lines(buf, 8, 9, false)[1]
say("  " .. filled)
check("the fresh fill applied", filled == "step = bind (map showNat fetch) save")
vim.cmd.write()
vim.wait(60000, function() return #vim.diagnostic.get(buf) == 0 end)
check("no problems left after the fill", #vim.diagnostic.get(buf) == 0)

local run = vim.fn.system({ os.getenv("GAUCHO") or "gaucho", "run", vim.api.nvim_buf_get_name(buf) })
say("  gaucho run: " .. vim.trim(run))
check("compiled and run from the editor: prints saved", vim.trim(run):match("saved$") ~= nil and vim.v.shell_error == 0)

say(fails == 0 and "all as expected" or (fails .. " differ"))
vim.cmd(fails == 0 and "qall!" or "cquit 1")
