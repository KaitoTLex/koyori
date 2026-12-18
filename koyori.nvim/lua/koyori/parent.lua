local api,fn,uv=vim.api,vim.fn,vim.uv
local context=require('koyori.context')
local request=require('koyori.channel')
local current
local function warn(s) vim.notify('koyori: '..s,vim.log.levels.WARN) end
local function dimensions()
  return {relative='editor',row=1,col=1,width=math.max(1,vim.o.columns-2),height=math.max(1,vim.o.lines-5),style='minimal'}
end
local function visible(t) return t.win and api.nvim_win_is_valid(t.win) and api.nvim_win_get_buf(t.win)==t.buf end
local function hide(t)
  if not visible(t) then return end
  if t.term then t.term:close() else api.nvim_win_hide(t.win) end
end
local function show(t)
  if not visible(t) then
    if t.term then
      t.term:open(); t.win=t.term.window; t.buf=t.term.bufnr
    else t.win=api.nvim_open_win(t.buf,true,dimensions()) end
  end
  -- koyori edits its prompt with Vim keys, so Esc must reach it even where a
  -- terminal <Esc> mapping leaves Terminal mode; Ctrl-\ Ctrl-N still does.
  if t.esc~=t.buf then
    t.esc=t.buf
    vim.keymap.set('t','<Esc>','<Esc>',{buffer=t.buf,desc='koyori: Esc for the prompt'})
  end
  api.nvim_set_current_win(t.win)
  vim.cmd.startinsert()
end
local function prompt(t,e)
  hide(t)
  local buf=api.nvim_create_buf(false,true)
  vim.bo[buf].buftype='acwrite'
  vim.bo[buf].bufhidden='wipe'
  vim.bo[buf].modeline=false
  vim.b[buf].koyori_prompt=true
  -- An instructions text names itself; the prompt is the session's.
  api.nvim_buf_set_name(buf,type(e.name)=='string' and 'koyori-instructions://'..e.name or 'koyori-prompt://'..t.session)
  api.nvim_buf_set_lines(buf,0,-1,false,vim.split(e.text,'\n',{plain=true}))
  vim.bo[buf].modified=false
  local win=api.nvim_open_win(buf,true,dimensions())
  local saving=false
  api.nvim_create_autocmd('BufWriteCmd',{buffer=buf,callback=function()
    if saving or t.closed then return warn('prompt unavailable') end
    local text=table.concat(api.nvim_buf_get_lines(buf,0,-1,false),'\n')
    if #text>65536 then return warn('prompt exceeds 64 KiB') end
    saving=true
    local tick=api.nvim_buf_get_changedtick(buf)
    request(t,{op='save',id=e.id,text=text},function(result,err)
      if not result then saving=false;return warn('draft not confirmed: '..err) end
      if not api.nvim_buf_is_valid(buf) or tick~=api.nvim_buf_get_changedtick(buf) then return warn('saved earlier revision; keep newer text') end
      vim.bo[buf].modified=false
      api.nvim_win_close(win,true);show(t)
    end)
  end})
  api.nvim_create_autocmd('BufWipeout',{buffer=buf,callback=function()
    if not saving and not t.closed then
      request(t,{op='cancel',id=e.id},function() show(t) end)
    end
  end})
end
local function deliver(t,e)
  if not visible(t) or t.win~=api.nvim_get_current_win() then return end
  if e.kind=='hide' then return hide(t) end
  if e.kind=='edit' then return prompt(t,e) end
  if e.kind=='jump' then
    local path=t.root..'/'..e.path
    if not context.file(t.root,path) then return warn('restricted path') end
    hide(t)
    local b=fn.bufadd(path)
    if api.nvim_buf_get_name(b)~=path or not context.file(t.root,path) then return warn('path changed') end
    fn.bufload(b)
    api.nvim_set_current_buf(b)
    api.nvim_win_set_cursor(0,{math.min(e.line,api.nvim_buf_line_count(b)),0})
  end
end
local function poll(t)
  if t.closed then return end
  request(t,{op='poll'},function(result,err)
    if not result then t.ready=false;return warn('editor '..err..'; reopen to reconnect') end
    vim.defer_fn(function() poll(t) end,100)
    t.thread=result.thread
    if result.event~=vim.NIL then deliver(t,result.event) end
    if uv.now()-t.checked>750 then t.checked=uv.now();context.refresh(t) end
  end)
end
local function insert(t,text)
  request(t,{op='insert',thread=t.thread,text=text},function(result,err)
    if not result then warn('insertion not confirmed: '..err) end
  end)
end
local function migrated(t)
  local maps=api.nvim_get_keymap('t')
  vim.list_extend(maps,api.nvim_buf_get_keymap(t.buf,'t'))
  for _,m in ipairs(maps) do
    if vim.keycode(m.lhs):sub(1,1)==' ' then return false end
  end
  return true
end
local function connect(t,text)
  local clear=migrated(t)
  if not clear then warn('remove the terminal Space mapping at its owner') end
  request(t,{op='attach',version=1,migrated=clear},function(reply,err)
    if not reply or reply.version~=1 then return warn('editor plugin v1, binary '..tostring(reply and reply.version or err)) end
    if not t.ready then poll(t) end
    t.ready=true;t.thread=reply.thread
    if text then insert(t,text) end
  end)
end
local function random(n)
  return uv.random(n):gsub('.',function(c) return ('%02x'):format(c:byte()) end)
end
-- The project's own session, as `koyori` in a terminal there opens: the
-- float is one more window onto it in the koyori service.
local function shared(root)
  local name=vim.fs.basename(root)
  if #name<=48 and name~='.' and name~='..' and name:match('^[%w_.][%w_.-]*$') then return name end
  return 'nv'..random(6)
end
return function(M,options,attached)
  local function project() return assert(uv.fs_realpath(fn.getcwd())) end
  local function open(text,review,origin,name,reopen)
    local root=project()
    -- Any child may run a real agent (auto-detected harness, remembered trust).
    if (origin and origin~=root) or (current and current.root~=root) then
      return warn('project changed; return to the original directory')
    end
    if current then
      if review or name then return warn('close the existing child first') end
      show(current)
      if current.instance then connect(current,text) else warn('handshake pending; retry') end
      return
    end
    local opts=options()
    local bin=fn.exepath(opts.bin or 'koyori')
    assert(bin:match('^/[%w_./+-]+$'),'expected a simple absolute koyori executable')
    -- A gateway launch gets a session of its own; named ones keep their name.
    local session=name or (review and 'nv'..random(6)) or shared(root)
    -- The window's handle: koyori answers this float's requests by it.
    local t={session=session,root=root,stamps={},checked=uv.now(),
      socket=vim.env.XDG_RUNTIME_DIR..'/koyori/'..session..'.sock',
      token=random(32),window=random(16)}
    local env={KOYORI_SESSION=session,KOYORI_EDITOR_TOKEN=t.token,KOYORI_EDITOR_WINDOW=t.window}
    local argv={bin}
    if name then
      if attached[name] or uv.fs_lstat(t.socket) then return warn('session already in use') end
      t.nonce=t.window
      env.KOYORI_EDITOR_SESSION=vim.json.encode({name,root,reopen,t.nonce})
      table.insert(argv,'--editor-session')
    end
    if review then
      env.KOYORI_EDITOR_GATEWAY=vim.json.encode({root,review[1],review[2]})
      vim.list_extend(argv,{'--trust-workspace','--harness','claude','--editor-gateway'})
    end
    context.refresh(t)
    if opts.toggleterm then
      local tt=require('toggleterm.terminal')
      assert(not tt.get(101,true),'toggleterm 101 occupied')
      -- autochdir would type `cd …` and Enter into the prompt, i.e. send it.
      assert(not require('toggleterm.config').get('autochdir'),'disable ToggleTerm autochdir')
      t.term=tt.Terminal:new({count=101,hidden=true,display_name='koyori',direction='float',cmd=table.concat(argv,' '),env=env,dir=t.root})
      show(t)
    else
      t.buf=api.nvim_create_buf(false,true)
      vim.bo[t.buf].bufhidden='hide'
      show(t)
      assert(fn.jobstart(argv,{term=true,cwd=t.root,env=env})>0,'koyori launch failed')
      api.nvim_create_autocmd('VimResized',{callback=function()
        if t.closed then return true end
        if visible(t) then api.nvim_win_set_config(t.win,dimensions()) end
      end})
    end
    current=t
    api.nvim_create_autocmd({'TermClose','BufWipeout'},{buffer=t.buf,once=true,callback=function() t.closed=true; current=nil end})
    M.attach(session,function(h)
      if not vim.tbl_contains(h.features,'editor-v1') then return warn('plugin editor v1, binary missing editor-v1') end
      t.instance=h.instance;connect(t,text)
    end,t.window)
  end
  local function review(args,name,reopen)
    if current then return warn('close the existing child first') end
    if #args~=2 or not args[1]:match('^[%w_.-]+$') or not args[2]:match('^[%w_./:+-]+$') then
      return warn('expected ROUTE MODEL (public identifiers only)')
    end
    local root=project()
    if root:find('%c') then return warn('unsafe project name') end
    local label=name and ((reopen and 'Reopen: ' or 'New: ')..name..'\n') or ''
    local message=label..('Project: %s\nClaude gateway: %s / %s\nTrust workspace, shell, CLI, hooks, login and tools for this child?\nSending can disclose code and allow changes.'):format(root,args[1],args[2])
    if fn.confirm(message,'&Cancel\n&Trust once',1)==2 then open(nil,args,root,name,reopen) end
  end
  for _,command in ipairs({'KoyoriNew','KoyoriReopen'}) do
    api.nvim_create_user_command(command,function(cmd)
      local name=cmd.fargs[1]
      if #name>48 or name=='.' or name=='..' or not name:match('^[%w_.][%w_.-]*$') then
        return warn('invalid session name')
      end
      local reopen=command=='KoyoriReopen'
      if #cmd.fargs>1 then return review(vim.list_slice(cmd.fargs,2),name,reopen) end
      open(nil,nil,project(),name,reopen)
    end,{nargs='+'})
  end
  api.nvim_create_user_command('KoyoriClaude',function(cmd)
    review(cmd.fargs)
  end,{nargs='+'})
  function M.toggle()
    if current and visible(current) then return hide(current) end
    open()
  end
  local function expand(template,kind)
    return context.expand(current and current.root or uv.fs_realpath(fn.getcwd()),template,kind)
  end
  function M.ask(template,kind)
    local origin=project()
    local text=expand(template or '@this: ',kind)
    vim.schedule(function() open(text,nil,origin) end)
  end
  function M.select()
    local origin=project()
    local list={'@this: ','@buffer','@buffers','@diagnostics','@marks','@quickfix','@visible'}
    local values={}
    for _,key in ipairs(list) do
      local ok,value=pcall(expand,key)
      if ok then values[key]=value end
    end
    vim.ui.select(list,{prompt='Insert context into draft'},vim.schedule_wrap(function(key)
      if not key then return end
      if not values[key] then return warn('no safe context for '..key) end
      open(values[key],nil,origin)
    end))
  end
  function M.operator(template)
    local previous=vim.go.operatorfunc
    function M._range(kind)
      vim.go.operatorfunc=previous
      M.ask(template,kind)
    end
    vim.go.operatorfunc="v:lua.require'koyori'._range"
    return 'g@'
  end
  function M.mappings()
    local map=vim.keymap.set
    map({'n','x'},'<leader>oa',function() M.ask('@this: ') end)
    map({'n','x'},'<leader>oe',M.select)
    map({'n','x'},'go',function() return M.operator('@this ...') end,{expr=true})
    map('n','goo',function() return M.operator('@this ...')..'_' end,{expr=true})
    map('n','<leader>slop',M.toggle)
  end
end
