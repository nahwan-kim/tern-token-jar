--!strict
-- Each host owns one set of preferences and one refresh schedule per service.
local card = require("./card")
local quota = require("./quota")
local collect = require("./collector")
local accounts = require("./accounts")
local settings = require("./settings")
local providers = require("./providers")
type Account = quota.Account
type Profile = { id: string, label: string, active: boolean }

local api = require("./api")
local services: { settings.Service } = {}
local function publish()
    tern.chrome.refresh()
    settings.refresh()
end

local function register(spec: providers.Provider)
    local provider, title, settingsKey = spec.id, spec.title, spec.key
    local enabled = tern.kv.get(spec.enabledKey)
    local remaining = provider == "antigravity" or provider == "grok"
    local claude = provider == "claude"
    local rawLabel = if claude then tern.kv.get("claudeDefaultLabel") else nil
    local defaultLabel = if type(rawLabel) == "string" and rawLabel:match("%S") and #rawLabel <= 200 then rawLabel else nil
    local prefs: accounts.Settings = tern.kv.get(settingsKey) or { order = {}, hidden = {}, preferred = {} }
    local labels: { [string]: string? } = prefs.labels or {}
    local original: { [string]: string } = {}
    -- Some CLIs keep a discoverable config folder after logout. A fresh login restores it.
    local signedOut: { [string]: number? } = prefs.signedOut or {}
    local state: quota.State = { title = title, provider = provider, spec = spec,
        single = not spec.managed,
        enabled = enabled == true or (enabled == nil and spec.defaultOn == true),
        accounts = {}, index = 1, page = 1, busy = false, refreshAfter = 0 }
    local byId: { [string]: Account } = {}
    local schedule: TimerHandle? = nil
    local apiDelay = if provider == "devinlocal" then 3600000 else 300000
    local retry = 60
    local rejectedUntil: { [string]: number? } = {}

    local function discover(profiles: { Profile }, scanned: boolean)
        local previous = state.accounts[state.index]
        table.clear(original)
        local fresh: { [string]: Account } = {}
        local legacy = provider == "codex" and tern.kv.get("preferred")
        for _, profile in profiles do
            local id = profile.id
            if legacy and profile.active then
                prefs.preferred[id] = prefs.preferred[id] or legacy
                tern.kv.set(settingsKey, prefs)
                tern.kv.set("preferred", nil)
            end
            local label = if id == "default" and defaultLabel then defaultLabel else profile.label
            local account: Account = byId[id] or { id = id, label = label, status = "checking" }
            original[id] = label
            account.label = labels[id] or label
            account.status = if prefs.hidden[id] then "hidden" elseif rejectedUntil[id] then "login_required" else "checking"
            account.preferred = prefs.preferred[id]
            fresh[id] = account
        end
        local changed = false
        for id in signedOut do
            if scanned and not fresh[id] and not claude then
                signedOut[id] = nil
                changed = true
            end
        end
        if changed then tern.kv.set(settingsKey, prefs) end
        local ordered: { Account } = {}
        local included: { [string]: boolean } = {}
        local function append(id: string)
            if fresh[id] and not included[id] and not signedOut[id] then
                table.insert(ordered, fresh[id])
                included[id] = true
            end
        end
        for _, id in prefs.order do append(id) end
        for _, profile in profiles do append(profile.id) end
        table.clear(byId)
        for id, account in fresh do byId[id] = account end
        state.accounts = ordered
        if #ordered == 0 and not state.pending then state.renaming = false end
        if #ordered == 0 or state.statusLine then state.removing = false end
        state.index = if previous then table.find(ordered, previous) or 1 else 1
        if previous ~= ordered[state.index] then state.page, state.expanded = 1, false end
    end

    local function receive(reply: any)
        if reply.profiles then
            local statusLine = claude and reply.live ~= true
            if state.statusLine ~= nil and state.statusLine ~= statusLine then
                table.clear(byId)
            end
            state.statusLine = statusLine
            discover(reply.profiles, reply.status ~= "missing_cli")
            if #reply.profiles == 0 then state.issue = reply.status end
        else
            local account = byId[reply.id]
            if not account or account.status ~= "checking" then state.issue = "invalid_response"; return end
            account.status = reply.status
            local removedAt = signedOut[account.id]
            local authenticated = reply.status == "ok" or reply.status == "duplicate"
                or reply.status == "unsupported_account" or reply.status == "unavailable"
            if removedAt and (if state.statusLine then (reply.collected_at or 0) > removedAt else authenticated) then
                signedOut[account.id] = nil
                tern.kv.set(settingsKey, prefs)
                table.insert(state.accounts, account)
            end
            if remaining and reply.status == "login_required" then rejectedUntil[reply.id] = tern.now() + 900000 end
            local old = account.snapshot
            if reply.status == "ok" or reply.status == "stale" then
                account.snapshot = reply
            elseif (spec.api and not api.transient(reply.status)) or state.statusLine or reply.status == "login_required" or reply.status == "unsupported_account"
                or reply.status == "unavailable" or reply.status == "duplicate" or reply.status == "profile_permissions"
                or (old and reply.owner and old.owner ~= reply.owner) then
                account.snapshot = nil
            end
            if not state.managing or account == state.accounts[state.index] then state.page = 1 end
        end
        publish()
    end

    local function stop()
        if schedule then schedule:cancel(); schedule = nil end
    end

    local refresh: () -> ()
    local function finish(issue: string?)
        state.busy = false
        state.issue = issue or state.issue
        if state.single and state.issue and #state.accounts > 0 then
            if spec.api and api.transient(state.issue) then
                state.accounts[1].status = state.issue
                state.issue = nil
            else
                discover({}, false)
            end
        end
        if #state.accounts == 0 and not state.issue then state.issue = "login_required" end
        local failed = state.issue ~= nil
        local login = state.issue == "login_required"
        for _, account in state.accounts do
            if account.status == "checking" then account.status = "failed" end
            if rejectedUntil[account.id] then continue end
            if claude and account.status == "login_required" then continue end
            if account.status == "login_required" then login = true end
            if account.status ~= "ok" and account.status ~= "hidden" and account.status ~= "duplicate" then failed = true end
        end
        local delay = if state.statusLine then 30 elseif not failed then 300 elseif login then 60 else retry
        retry = if failed and not login then math.min(300, retry * 2) else 60
        local account = state.accounts[1]
        if spec.api and account and account.status == "rate_limited" then state.refreshAfter = tern.now() + apiDelay end
        tern.timer(math.max(0, state.refreshAfter - tern.now()), function() publish() end)
        if spec.api then
            if not (account and api.blocked(account.status)) then schedule = tern.timer(apiDelay, refresh) end
        elseif not spec.manual then schedule = tern.timer(delay * 1000, refresh) end
        publish()
    end

    refresh = function()
        if state.busy or not state.enabled then return end
        stop()
        local waitMs = state.refreshAfter - tern.now()
        if waitMs > 0 then
            if not spec.manual then schedule = tern.timer(waitMs, refresh) end
            publish()
            return
        end
        state.busy = true
        if not state.managing then state.page = 1 end
        state.issue = nil
        state.refreshAfter = tern.now() + (if provider == "devinlocal" then apiDelay elseif spec.api then 60000 elseif state.statusLine then 5000 else 30000)
        for id, untilMs in rejectedUntil do
            if untilMs and tern.now() >= untilMs then rejectedUntil[id] = nil end
        end
        for _, account in state.accounts do
            if not prefs.hidden[account.id] and not rejectedUntil[account.id] then
                account.status = "checking"
                if state.single and not spec.api then account.snapshot = nil end
            end
        end
        publish()
        local hidden: { string } = {}
        for id, disabled in prefs.hidden do
            if disabled then table.insert(hidden, id) end
        end
        for id in rejectedUntil do table.insert(hidden, id) end
        collect(spec, hidden, receive, finish)
    end

    local accountAction = accounts({ state = state, prefs = prefs, settingsKey = settingsKey,
        original = original, labels = labels, byId = byId, signedOut = signedOut,
        rejectedUntil = rejectedUntil, refresh = refresh, stop = stop, publish = publish })

    local function dispatch(ev: WidgetActionEvent, cx: EffectCx, view: quota.State)
        if state.pending then return end
        if ev.row == "service" and not state.busy then
            local enable = ev.act == "enable"
            if (not enable and ev.act ~= "disable") or enable == state.enabled then return end
            if not pcall(tern.kv.set, spec.enabledKey, enable) then
                state.notice = "조회 설정을 저장하지 못했습니다. 다시 시도하세요."
                publish()
                return
            end
            state.enabled, state.notice = enable, nil
            if enable then
                if spec.manual then publish() else refresh() end
                return
            end
            stop()
            table.clear(byId)
            table.clear(rejectedUntil)
            state.accounts, state.index, state.page = {}, 1, 1
            state.managing, state.removing, state.renaming, state.expanded = false, false, false, false
            state.statusLine, state.issue = nil, nil
            publish()
            return
        end
        if not state.enabled then return end
        if ev.row == "status" and (ev.act == "settings" or ev.act == "done") then
            state.removing, state.renaming, state.notice = false, false, nil
            state.managing, state.page, state.expanded = ev.act == "settings", 1, false
            publish()
            return
        end
        if ev.row == "overview" and not state.managing then
            -- Repeated clicks on the same button must select the same page.
            state.page = tonumber(ev.act:match("^%d+$")) or 1
            publish()
            return
        end
        if ev.act == "refresh" and ev.row == "status" and quota.canRefresh(state) then
            table.clear(rejectedUntil)
            return refresh()
        end
        if state.single and ev.act ~= "limits" and ev.act ~= "select" and ev.act ~= "more" then return end
        accountAction(ev, cx, view)
    end

    table.insert(services, { state = state, icon = spec.icon, summary = spec.summary, dispatch = dispatch })
    local styles: { WidgetStyle } = { "text", "bar", "ring" }
    if spec.unit or spec.api then styles = { "text" } end
    tern.chrome.widget(provider, {
        name = title,
        icon = spec.icon,
        description = spec.summary,
        styles = styles,
        render = function() return card.render(state) end,
    })

    tern.on("widget_action", function(ev: WidgetActionEvent, cx: EffectCx)
        if ev.widget ~= provider then return end
        if ev.act == "openSettings" then
            cx:open("tern-token-jar:settings", { window = ev.window })
            return
        end
        dispatch(ev, cx, state)
    end)
    if not spec.manual then refresh() end
end

for _, spec in providers do register(spec) end
settings.define(services)
