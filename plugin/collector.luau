--!strict
-- A single refresh streams discovery followed by one result per enabled home.
local verify = require("./platform")
local providers = require("./providers")
local api = require("./api")
local failures: { [string]: boolean } = {
    missing_key = true, missing_account = true, invalid_config = true, api_denied = true,
    rate_limited = true, service_busy = true, partial = true,
    missing_data = true,
    duplicate = true, missing_cli = true, login_required = true, unsupported_account = true,
    unavailable = true, invalid_response = true, timed_out = true, failed = true, profile_permissions = true,
}

local function validList(reply: any, spec: providers.Provider): boolean
    local provider = spec.id
    if reply.provider ~= provider or type(reply.profiles) ~= "table" then return false end
    if #reply.profiles == 0 then
        if provider == "claude" then return reply.status == "awaiting_statusline" end
        if not spec.managed then
            return failures[reply.status] == true
        end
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

local function validDate(value: any): boolean
    return value == nil or (type(value) == "string" and value:match("^%d%d%d%d%-%d%d%-%d%d$") ~= nil)
end

local function validResult(reply: any, spec: providers.Provider): boolean
    local provider = spec.id
    local codex = provider == "codex"
    local reviews = provider == "coderabbit"
    local augment = provider == "augment"
    local allowsMissing = provider == "antigravity"
    local remaining = allowsMissing or provider == "grok" or not spec.managed
    if type(reply.id) ~= "string" or type(reply.status) ~= "string" then return false end
    if reply.status ~= "ok" and not (provider == "claude" and reply.status == "stale") then
        return failures[reply.status] == true
    end
    if type(reply.collected_at) ~= "number" or type(reply.windows) ~= "table" then return false end
    if reply.topup_credits ~= nil and (spec.id ~= "jetbrains" or type(reply.topup_credits) ~= "number"
        or reply.topup_credits < 0 or reply.topup_credits >= math.huge) then return false end
    if spec.api then return #reply.windows == 0 and api.valid(reply.metrics) end
    if spec.unit and not reviews then
        return reply.unit == spec.unit and type(reply.amount) == "number" and reply.amount >= 0
            and reply.amount < math.huge and #reply.windows == 0 and reply.reviews == nil
            and (spec.unit ~= "tokens24" or reply.amount % 1 == 0)
    end
    if reply.amount ~= nil or reply.unit ~= nil then return false end
    if reviews then
        return #reply.windows == 0 and type(reply.reviews) == "number" and reply.reviews >= 0 and reply.reviews % 1 == 0
            and (reply.billing == nil or type(reply.billing) == "boolean") and validDate(reply.ends_on)
    end
    if #reply.windows == 0 or reply.reviews ~= nil then return false end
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
            or not validDate(w.ends_on)
            or (w.credits ~= nil and (not augment or type(w.credits) ~= "number" or w.credits < 0 or w.credits % 1 ~= 0))
            or (w.minutes ~= nil and type(w.minutes) ~= "number")
            or (w.resets_at ~= nil and type(w.resets_at) ~= "number") then return false end
        local value = if remaining then w.remaining_percent else w.used_percent
        if value == nil then
            if not allowsMissing or w.used_percent ~= nil then return false end
        elseif type(value) ~= "number" or value < 0 or value > 100 then return false end
    end
    return true
end

local function run(spec: providers.Provider, hidden: { string }, receive: (any) -> (), finish: (string?) -> ())
    local provider = spec.id
    local child: Child? = nil
    local deadline: TimerHandle? = nil
    local closed = false
    local listed = false
    local reported = false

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
        if not (if listed then validResult(reply, spec) else validList(reply, spec)) then return complete("invalid_response") end
        if listed and spec.api then
            if reported or reply.id ~= "default" then return complete("invalid_response") end
            reported = true
        end
        listed = true
        arm()
        receive(reply)
    end

    local function start(binary: string)
        local input = tern.json.encode(tern.json.array(hidden))
        local argv = if provider == "codex" then { binary } else { binary, provider }
        local proc = tern.process.spawn(argv, {
            env = api.mask(provider),
            stdout = line,
            exit = function(result)
                child = nil
                complete(if result.status ~= 0 then "failed" elseif not listed or (spec.api and not reported and not table.find(hidden, "default")) then "invalid_response" else nil)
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
    if not pcall(verify, launch, api.mask()) then complete("package_error") end
end

return run
