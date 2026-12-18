--!strict
-- A single refresh streams discovery followed by one result per enabled home.
local verify = require("./platform")
local failures: { [string]: boolean } = {
    duplicate = true, missing_cli = true, login_required = true, unsupported_account = true,
    unavailable = true, invalid_response = true, timed_out = true, failed = true, profile_permissions = true,
}

local function validList(reply: any, provider: string): boolean
    if reply.provider ~= provider or type(reply.profiles) ~= "table" then return false end
    if #reply.profiles == 0 then
        if provider == "claude" then return reply.status == "awaiting_statusline" end
        return reply.status == "login_required" or reply.status == "missing_cli"
    end
    local ids: { [string]: boolean } = {}
    for _, p in reply.profiles do
        if type(p) ~= "table" or type(p.id) ~= "string" or #p.id > 25 or ids[p.id]
            or type(p.label) ~= "string" or type(p.active) ~= "boolean" then return false end
        ids[p.id] = true
    end
    return true
end

local function validResult(reply: any, provider: string): boolean
    local codex = provider == "codex"
    local allowsMissing = provider == "antigravity"
    local remaining = allowsMissing or provider == "grok"
    if type(reply.id) ~= "string" or type(reply.status) ~= "string" then return false end
    if reply.status ~= "ok" and not (provider == "claude" and reply.status == "stale") then
        return failures[reply.status] == true
    end
    if type(reply.collected_at) ~= "number" or type(reply.windows) ~= "table" or #reply.windows == 0 then return false end
    local summary = reply.codex_reset
    if summary ~= nil and (not codex or type(summary) ~= "table"
        or type(summary.left) ~= "number" or summary.left < 0 or summary.left % 1 ~= 0
        or (summary.expires_at ~= nil and type(summary.expires_at) ~= "number")) then return false end
    if reply.reset_credits ~= nil then
        if provider ~= "claude" or type(reply.reset_credits) ~= "table" then return false end
        for _, credit in reply.reset_credits do
            if type(credit) ~= "table" or type(credit.left) ~= "number" or credit.left < 0 or credit.left % 1 ~= 0
                or type(credit.fable) ~= "boolean" or (credit.expires_at ~= nil and type(credit.expires_at) ~= "number") then return false end
        end
    end
    for _, w in reply.windows do
        if type(w) ~= "table" or type(w.group) ~= "string" or type(w.slot) ~= "string"
            or (w.minutes ~= nil and type(w.minutes) ~= "number")
            or (w.resets_at ~= nil and type(w.resets_at) ~= "number") then return false end
        local value = if remaining then w.remaining_percent else w.used_percent
        if value == nil then
            if not allowsMissing or w.used_percent ~= nil then return false end
        elseif type(value) ~= "number" or value < 0 or value > 100 then return false end
    end
    return true
end

local function run(provider: string, hidden: { string }, receive: (any) -> (), finish: (string?) -> ())
    local child: Child? = nil
    local deadline: TimerHandle? = nil
    local closed = false
    local listed = false

    local function complete(issue: string?)
        if closed then return end
        closed = true
        if deadline then deadline:cancel() end
        if issue and child then child:kill("kill") end
        finish(issue)
    end

    local function arm()
        if deadline then deadline:cancel() end
        deadline = tern.timer(20000, function() complete("timed_out") end)
    end

    local function line(text: string)
        if closed then return end
        local ok, reply = pcall(tern.json.decode, text)
        if not ok or type(reply) ~= "table" then return complete("invalid_response") end
        if not listed and reply.status == "discovery_failed" then return complete("discovery_failed") end
        if not (if listed then validResult(reply, provider) else validList(reply, provider)) then return complete("invalid_response") end
        listed = true
        arm()
        receive(reply)
    end

    local function start(binary: string)
        local input = tern.json.encode(tern.json.array(hidden))
        local argv = if provider == "codex" then { binary } else { binary, provider }
        local proc = tern.process.spawn(argv, {
            stdout = line,
            exit = function(result)
                child = nil
                complete(if result.status ~= 0 then "failed" elseif not listed then "invalid_response" else nil)
            end,
        })
        child = proc
        arm()
        proc:write(input .. "\n")
        proc:close_stdin()
    end
    local function launch(binary: string?)
        if not binary or not pcall(start, binary) then complete("package_error") end
    end
    if not pcall(verify, launch) then complete("package_error") end
end

return run
