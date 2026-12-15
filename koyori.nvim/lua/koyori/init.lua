-- Palette-only attach remains independent of opt-in launch authority.
local M, opts, attached = {}, {}, {}
local groups = { 'Normal', 'NormalFloat', 'Visual', 'Comment', 'LineNr', 'Normal',
  'Title', 'Bold', 'DiagnosticError', 'Constant', 'DiagnosticWarn', 'DiagnosticOk',
  'DiagnosticInfo', 'Function', 'Statement', 'Special' }

local function snapshot()
  if opts.base16 then return opts.base16 end
  local function hl(name)
    return vim.api.nvim_get_hl(0, { name = name, link = false, create = false })
  end
  local normal = hl('Normal')
  local fg = normal.fg or (vim.o.background == 'light' and 0 or 0xffffff)
  local p = {}
  for i, name in ipairs(groups) do
    local color = hl(name)[i <= 3 and 'bg' or 'fg']
    local fallback = i <= 3 and (normal.bg or (0xffffff - fg)) or fg
    p[('base%02X'):format(i-1)] = ('#%06x'):format(color or fallback)
  end
  if not normal.bg then p.base00 = 'default' end
  return p
end

local function request(target, action, args, done)
  local argv = {target.bin, '--session', target.session, 'action', action, vim.json.encode(args)}
  vim.system(argv, {text=true, timeout=2000}, vim.schedule_wrap(function(result)
    local ok, value = pcall(vim.json.decode, result.stdout or '')
    done(result.code == 0 and ok and value or nil, result.stderr)
  end))
end

-- Serialize updates per child; coalesce changes during an outstanding request.
local function push(t)
  if not t.instance or t.busy then t.dirty = true; return end
  local args = {instance=t.instance, editor=t.owner}
  if t.closed then args.detach = true else args.base16 = snapshot() end
  t.busy, t.dirty = true, false
  request(t, 'palette', args, function(result, err)
    t.busy = false
    if not result and not t.closed then
      vim.notify('koyori: palette rejected: '..(err or ''), vim.log.levels.WARN)
    end
    if t.dirty then push(t) end
  end)
end

function M.setup(options)
  opts = options or {}
  if opts.mappings then M.mappings() end
  for _, t in pairs(attached) do push(t) end
end

function M.detach(session)
  local t = attached[session]
  if not t then return end
  attached[session], t.closed = nil, true
  vim.api.nvim_del_augroup_by_id(t.group)
  if t.instance then push(t) end
end

function M.attach(session, ready, expected)
  assert(session:match('^[%w_.-]+$') and #session <= 48, 'invalid session')
  if attached[session] then return push(attached[session]) end
  local t = {session=session, bin=opts.bin or 'koyori', owner=tostring(vim.fn.getpid())..':'..tostring(vim.uv.hrtime())}
  attached[session] = t
  t.group = vim.api.nvim_create_augroup('koyori.palette.'..session, {clear=true})
  vim.api.nvim_create_autocmd('ColorScheme', {group=t.group, callback=function() push(t) end})
  local buf = vim.api.nvim_get_current_buf()
  vim.api.nvim_create_autocmd('BufWinEnter', {group=t.group, buffer=buf, callback=function() push(t) end})
  vim.api.nvim_create_autocmd({'TermClose','BufWipeout'}, {group=t.group, buffer=buf, callback=function() M.detach(session) end})
  -- A launched float names its window; koyori answers with it as instance.
  local args = {versions={1}, window=expected}
  local function hello(retries)
    if t.closed then return end
    request(t, 'hello', args, function(reply, err)
      if t.closed then return end
      if not reply and retries > 0 then
        vim.defer_fn(function() hello(retries-1) end, 50)
      elseif reply and reply.version == 1 and reply.session == session and (not expected or reply.instance==expected) and vim.tbl_contains(reply.features, 'palette') then
        t.instance = reply.instance
        push(t)
        if ready then ready(reply) end
      else
        M.detach(session)
        vim.notify('koyori: plugin v1, binary '..tostring(reply and reply.version or err or 'unavailable'), vim.log.levels.WARN)
      end
    end)
  end
  -- The first float may start the koyori service: allow it five seconds.
  hello(100)
end
require('koyori.parent')(M,function() return opts end,attached)
return M
