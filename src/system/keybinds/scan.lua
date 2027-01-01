-- Omarchist keybind scanner.
--
-- Evaluates the user's ~/.config/hypr/hyprland.lua (path in arg[1]) with a
-- stubbed `hl` table, the same technique Omarchy's own
-- `omarchy-menu-keybindings` uses, and prints one tab-separated record per
-- hl.bind / hl.unbind call in registration order:
--
--   bind   <seq> <source> <keys> <description> <kind> <arg> <flags>
--   unbind <seq> <source> <keys>
--   config <seq> <source> <path> <json>
--   error  <seq> <message>
--   done   <seq>
--
-- Fields are escaped (\\ \t \n \r). `kind` is `exec` (shell command), `lua`
-- (an hl.dsp.* expression reconstructed as source text) or `fn` (an opaque
-- Lua function). `source` is the Lua file that declared the bind, skipping
-- Omarchy's helpers.lua wrapper frames. `flags` is a comma-separated list of
-- the boolean bind options that are set.
--
-- A `config` record is one leaf of an hl.config call: `path` is the dotted
-- option name (`general.gaps_in`, `input.touchpad.scroll_factor`), whether
-- the call nested tables or used dotted keys, and `json` is its value as
-- JSON (string, number, boolean, or an array for Vec2-like tables). Later
-- records override earlier ones for the same path, as in Hyprland.

local config_path = arg and arg[1] or ((os.getenv("HOME") or "") .. "/.config/hypr/hyprland.lua")
local seq = 0

local option_names = {
  "locked",
  "repeating",
  "release",
  "mouse",
  "non_consuming",
  "transparent",
  "ignore_mods",
  "long_press",
  "submap_universal",
}

local function esc(value)
  local text = tostring(value == nil and "" or value)
  text = text:gsub("\\", "\\\\"):gsub("\t", "\\t"):gsub("\n", "\\n"):gsub("\r", "\\r")
  return text
end

local function emit(fields)
  local out = {}
  for index, field in ipairs(fields) do
    out[index] = esc(field)
  end
  print(table.concat(out, "\t"))
end

-- The file whose code called hl.bind/hl.unbind. Level 1 is the stub itself;
-- Omarchy's o.bind/o.rebind live in helpers.lua and are skipped so the bind
-- is attributed to the bindings file that invoked them.
local function caller_source()
  for level = 2, 40 do
    local info = debug.getinfo(level, "S")
    if not info then
      break
    end
    local source = info.source or ""
    if source:sub(1, 1) == "@" and not source:find("/default/hypr/helpers.lua", 1, true) then
      return source:sub(2)
    end
  end
  return ""
end

local function lua_literal(value)
  local value_type = type(value)

  if value_type == "string" then
    return string.format("%q", value)
  elseif value_type == "number" or value_type == "boolean" then
    return tostring(value)
  elseif value_type == "table" then
    local parts = {}
    local keys = {}
    local array_length = #value

    for index = 1, array_length do
      parts[#parts + 1] = lua_literal(value[index])
    end

    for key in pairs(value) do
      if not (type(key) == "number" and key >= 1 and key <= array_length and math.floor(key) == key) then
        keys[#keys + 1] = key
      end
    end

    table.sort(keys, function(left, right)
      return tostring(left) < tostring(right)
    end)

    for _, key in ipairs(keys) do
      local key_prefix
      if type(key) == "string" and key:match("^[%a_][%w_]*$") then
        key_prefix = key .. " = "
      else
        key_prefix = "[" .. lua_literal(key) .. "] = "
      end

      parts[#parts + 1] = key_prefix .. lua_literal(value[key])
    end

    return "{ " .. table.concat(parts, ", ") .. " }"
  end

  return "nil"
end

local function call_expression(path, ...)
  local args = {}

  for index = 1, select("#", ...) do
    args[index] = lua_literal(select(index, ...))
  end

  return path .. "(" .. table.concat(args, ", ") .. ")"
end

local function json_string(value)
  local escaped = value:gsub('[%c"\\]', function(char)
    if char == '"' then
      return '\\"'
    elseif char == "\\" then
      return "\\\\"
    elseif char == "\n" then
      return "\\n"
    elseif char == "\r" then
      return "\\r"
    elseif char == "\t" then
      return "\\t"
    end
    return string.format("\\u%04x", char:byte())
  end)
  return '"' .. escaped .. '"'
end

-- Every key is 1..n, so the table is a sequence (a Vec2 or gradient list).
local function is_sequence(value)
  local length = #value
  for key in pairs(value) do
    if type(key) ~= "number" or key < 1 or key > length or math.floor(key) ~= key then
      return false
    end
  end
  return true
end

local function json_value(value)
  local value_type = type(value)
  if value_type == "string" then
    return json_string(value)
  elseif value_type == "number" then
    if value ~= value or value == math.huge or value == -math.huge then
      return "null"
    elseif math.floor(value) == value and math.abs(value) < 2 ^ 53 then
      return string.format("%d", value)
    end
    return string.format("%.17g", value)
  elseif value_type == "boolean" then
    return tostring(value)
  elseif value_type == "table" then
    if value.x ~= nil and value.y ~= nil then
      return "[" .. json_value(value.x) .. "," .. json_value(value.y) .. "]"
    end
    local parts = {}
    for index = 1, #value do
      parts[index] = json_value(value[index])
    end
    return "[" .. table.concat(parts, ",") .. "]"
  end
  return "null"
end

-- Walks an hl.config table and emits one record per leaf. A table with
-- string keys is a section (or a dotted key's tail); a sequence or an
-- {x, y} table is a value.
local function emit_config(prefix, value, source)
  if type(value) == "table" and not is_sequence(value) and not (value.x ~= nil and value.y ~= nil) then
    local entries = {}
    for key, child in pairs(value) do
      entries[#entries + 1] = { name = tostring(key), child = child }
    end
    table.sort(entries, function(left, right)
      return left.name < right.name
    end)
    for _, entry in ipairs(entries) do
      local path = prefix == "" and entry.name or (prefix .. "." .. entry.name)
      emit_config(path, entry.child, source)
    end
    return
  end
  seq = seq + 1
  emit({ "config", seq, source, prefix, json_value(value) })
end

local function dispatcher(kind, arg, expr)
  return {
    __omarchist_dispatcher = true,
    kind = kind or "",
    arg = arg or "",
    expr = expr or "",
  }
end

-- `hl.dsp.window.close()` and friends are reconstructed as source text so
-- they can be re-emitted verbatim under a different chord.
local function dsp_proxy(path)
  return setmetatable({ path = path }, {
    __index = function(self, key)
      return dsp_proxy(self.path .. "." .. tostring(key))
    end,
    __call = function(self, ...)
      local first_arg = ...
      local expr = call_expression(self.path, ...)

      if self.path == "hl.dsp.exec_cmd" and type(first_arg) == "string" and select("#", ...) == 1 then
        return dispatcher("exec", first_arg, expr)
      end

      return dispatcher("lua", expr, expr)
    end,
  })
end

-- Stand-in for every Hyprland value the config reads while only its binds
-- and options are wanted, as in Omarchy's own `omarchy-menu-keybindings`. It
-- has to survive what configs do with such values at load time: `ipairs`
-- over it yields nothing (below), its length is 0, and comparisons,
-- arithmetic and concatenation give harmless values instead of raising and
-- ending the scan halfway through the config.
local noop
local function zero()
  return 0
end
local function never()
  return false
end
noop = setmetatable({}, {
  -- A collection answers its first index and `list[#list]` (which is 0) with
  -- a stand-in and every other number with nil, so `while list[i] do` ends.
  __index = function(_, key)
    if type(key) == "number" and key ~= 1 and key ~= 0 then
      return nil
    end
    return noop
  end,
  __call = function()
    return noop
  end,
  __len = zero,
  __lt = never,
  __le = never,
  __unm = zero,
  __add = zero,
  __sub = zero,
  __mul = zero,
  __div = zero,
  __mod = zero,
  __idiv = zero,
  __pow = zero,
  __concat = function(left, right)
    if rawequal(left, noop) then
      return tostring(right)
    end
    return tostring(left)
  end,
  __tostring = function()
    return ""
  end,
})

local raw_ipairs = ipairs
function ipairs(list)
  if rawequal(list, noop) then
    return function() end, list, 0
  end
  return raw_ipairs(list)
end

local function classify(bind_dispatcher)
  local kind = type(bind_dispatcher)

  if kind == "string" then
    return "exec", bind_dispatcher
  elseif kind == "table" and bind_dispatcher.__omarchist_dispatcher then
    return bind_dispatcher.kind, bind_dispatcher.arg
  elseif kind == "function" then
    -- Omarchy records what a function bind stands for: a command to run, or
    -- a Lua expression that returns the same function.
    local helpers = rawget(_G, "o")
    if type(helpers) == "table" then
      local command = type(helpers.bind_commands) == "table" and helpers.bind_commands[bind_dispatcher]
      if type(command) == "string" and command ~= "" then
        return "exec", command
      end
      local expression = type(helpers.bind_expressions) == "table" and helpers.bind_expressions[bind_dispatcher]
      if type(expression) == "string" and expression ~= "" then
        return "lua", expression
      end
    end
    return "fn", ""
  end

  return "lua", tostring(bind_dispatcher)
end

local current_submap = ""

local function in_root_submap()
  return current_submap == "" or current_submap == "reset"
end

hl = setmetatable({
  dsp = dsp_proxy("hl.dsp"),
  submap = function(name)
    if type(name) == "string" and name ~= "reset" then
      current_submap = name
    else
      current_submap = ""
    end
    return noop
  end,
  define_submap = function(name, fn)
    if type(fn) == "function" then
      local previous = current_submap
      if type(name) == "string" and name ~= "reset" then
        current_submap = name
      else
        current_submap = ""
      end
      pcall(fn)
      current_submap = previous
    end
    return noop
  end,
  bind = function(keys, bind_dispatcher, opts)
    if not in_root_submap() then
      return noop
    end
    seq = seq + 1
    opts = opts or {}

    local kind, arg = classify(bind_dispatcher)
    local flags = {}
    for _, name in ipairs(option_names) do
      if opts[name] then
        flags[#flags + 1] = name
      end
    end

    emit({
      "bind",
      seq,
      caller_source(),
      keys,
      opts.description or opts.desc or "",
      kind,
      arg,
      table.concat(flags, ","),
    })

    return noop
  end,
  unbind = function(keys)
    if not in_root_submap() then
      return
    end
    seq = seq + 1
    emit({ "unbind", seq, caller_source(), keys })
  end,
  config = function(options)
    if type(options) == "table" then
      emit_config("", options, caller_source())
    end
  end,
}, {
  -- `hl.get_config` answers nil, as Hyprland does for an option nothing set.
  -- Every other getter and call (hl.get_windows, hl.on, hl.env, hl.monitor...)
  -- is the stand-in above, which is what Omarchy's own scanner gives the
  -- config and so what its code is written to load against.
  __index = function(_, key)
    if key == "get_config" then
      return function()
        return nil
      end
    end
    return noop
  end,
})

-- Stub filesystem-mutating and shell-spawning calls before evaluating user
-- configs so scanning can never remove live hold markers or mutate state.
if type(os) == "table" then
  os.remove = function()
    return nil
  end
  os.rename = function()
    return nil
  end
  os.execute = function()
    return nil
  end
end

local file = io.open(config_path, "r")
if file then
  file:close()
  local ok, err = pcall(dofile, config_path)
  if not ok then
    emit({ "error", seq, tostring(err) })
  end
else
  emit({ "error", seq, "Cannot open " .. tostring(config_path) })
end

emit({ "done", seq })
