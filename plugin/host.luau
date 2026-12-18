--!strict
-- The daemon is the only writer. Window replicas receive the rendered card, not login data.
local card = require("./card")
local collect = require("./collector")
type Account = card.Account
type Profile = { id: string, label: string, active: boolean }
type Settings = { order: { string }, hidden: { [string]: boolean? }, preferred: { [string]: string } }

-- A local alias distinguishes sources without publishing a machine name.
local function register(provider: string, title: string, icon: string, settingsKey: string, enabledKey: string?)
    local remaining = provider == "antigravity" or provider == "grok"
    local claude = provider == "claude"
    local rawLabel = if claude then tern.kv.get("claudeDefaultLabel") else nil
    local defaultLabel = if type(rawLabel) == "string" and rawLabel:match("%S") and #rawLabel <= 200 then rawLabel else nil
    local prefs: Settings = tern.kv.get(settingsKey) or { order = {}, hidden = {}, preferred = {} }
    local state: card.State = { title = title, provider = provider,
        enabled = not enabledKey or tern.kv.get(enabledKey) == true,
        accounts = {}, index = 1, page = 1, busy = false, refreshAfter = 0 }
    local byId: { [string]: Account } = {}
    local schedule: TimerHandle? = nil
    local retry = 60
    local rejectedUntil: { [string]: number? } = {}

    local function discover(profiles: { Profile })
        local previous = state.accounts[state.index]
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
            account.status = if prefs.hidden[id] then "hidden" elseif rejectedUntil[id] then "login_required" else "checking"
            account.preferred = prefs.preferred[id]
            fresh[id] = account
        end
        local ordered: { Account } = {}
        local included: { [string]: boolean } = {}
        local function append(id: string)
            if fresh[id] and not included[id] then
                table.insert(ordered, fresh[id])
                included[id] = true
            end
        end
        for _, id in prefs.order do append(id) end
        for _, profile in profiles do append(profile.id) end
        byId = fresh
        state.accounts = ordered
        state.index = if previous then table.find(ordered, previous) or 1 else 1
        if previous ~= ordered[state.index] then state.page, state.expanded = 1, false end
    end

    local function receive(reply: any)
        if reply.profiles then
            local statusLine = claude and reply.live ~= true
            if state.statusLine ~= nil and state.statusLine ~= statusLine then
                byId = {}
            end
            state.statusLine = statusLine
            discover(reply.profiles)
            if #reply.profiles == 0 then state.issue = reply.status end
        else
            local account = byId[reply.id]
            if not account or account.status ~= "checking" then state.issue = "invalid_response"; return end
            account.status = reply.status
            if remaining and reply.status == "login_required" then rejectedUntil[reply.id] = tern.now() + 900000 end
            local old = account.snapshot
            if reply.status == "ok" or reply.status == "stale" then
                account.snapshot = reply
            elseif state.statusLine or reply.status == "login_required" or reply.status == "unsupported_account"
                or reply.status == "unavailable" or reply.status == "duplicate" or reply.status == "profile_permissions"
                or (old and reply.owner and old.owner ~= reply.owner) then
                account.snapshot = nil
            end
            if not state.managing or account == state.accounts[state.index] then state.page = 1 end
        end
        tern.chrome.refresh()
    end

    local refresh: () -> ()
    local function finish(issue: string?)
        state.busy = false
        state.issue = issue or state.issue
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
        tern.timer(math.max(0, state.refreshAfter - tern.now()), function() tern.chrome.refresh() end)
        schedule = tern.timer(delay * 1000, refresh)
        tern.chrome.refresh()
    end

    refresh = function()
        if state.busy or not state.enabled then return end
        if schedule then schedule:cancel(); schedule = nil end
        local waitMs = state.refreshAfter - tern.now()
        if waitMs > 0 then
            schedule = tern.timer(waitMs, refresh)
            tern.chrome.refresh()
            return
        end
        state.busy = true
        if not state.managing then state.page = 1 end
        state.issue = nil
        state.refreshAfter = tern.now() + (if state.statusLine then 5000 else 30000)
        for id, untilMs in rejectedUntil do
            if untilMs and tern.now() >= untilMs then rejectedUntil[id] = nil end
        end
        for _, account in state.accounts do
            if not prefs.hidden[account.id] and not rejectedUntil[account.id] then account.status = "checking" end
        end
        tern.chrome.refresh()
        local hidden: { string } = {}
        for id, disabled in prefs.hidden do
            if disabled then table.insert(hidden, id) end
        end
        for id in rejectedUntil do table.insert(hidden, id) end
        collect(provider, hidden, receive, finish)
    end

    local styles: { WidgetStyle } = { "text", "bar", "ring" }
    tern.chrome.widget(provider, {
        name = title,
        icon = icon,
        description = "계정별 잔여율을 나란히 표시합니다. 카드에서 한도와 초기화 시각을 확인하세요.",
        styles = styles,
        render = function() return card.render(state) end,
    })

    tern.on("widget_action", function(ev: WidgetActionEvent)
        if ev.widget ~= provider then return end
        if enabledKey and ev.row == "service" and not state.busy then
            if ev.act == "enable" and not state.enabled then
                tern.kv.set(enabledKey, true)
                state.enabled = true
                return refresh()
            elseif ev.act == "disable" and state.enabled then
                tern.kv.set(enabledKey, nil)
                if schedule then schedule:cancel(); schedule = nil end
                state.enabled = false
                state.managing = false
                state.statusLine = nil
                table.clear(rejectedUntil)
                state.accounts, byId = {}, {}
                state.index, state.page = 1, 1
                state.issue = nil
                tern.chrome.refresh()
            end
            return
        end
        if not state.enabled then return end
        if ev.row == "status" and (ev.act == "settings" or ev.act == "done") then
            state.managing, state.page, state.expanded = ev.act == "settings", 1, false
            tern.chrome.refresh()
            return
        end
        if ev.row == "overview" and not state.managing then
            -- Repeated clicks on the same button must select the same page.
            state.page = tonumber(ev.act:match("^%d+$")) or 1
            tern.chrome.refresh()
            return
        end
        if ev.act == "refresh" and ev.row == "status" and not state.busy and tern.now() >= state.refreshAfter then
            table.clear(rejectedUntil)
            return refresh()
        end
        if not state.managing then return end
        local accounts = state.accounts
        local index = state.index
        if ev.act == "toggle" or ev.act == "up" or ev.act == "down" or ev.act == "list" or ev.act == "limits" then
            local target = ev.row:match(if ev.act == "limits" then "^limits:(.+)$" else "^account:(.+)$")
            local item = if target then byId[target] else nil
            if not item then return end
            local position = table.find(accounts, item)
            if not position then return end
            index = position
        end
        local account = accounts[index]
        if not account then return end
        local id, data = account.id, account.snapshot
        -- A refresh can invalidate a button between rendering and delivery.
        if ev.act == "limits" then
            if account.status ~= "ok" or not data or #data.windows < 2 then return end
            state.expanded = not (state.expanded and state.index == index)
            state.index, state.page = index, 1
        elseif ev.act == "list" then
            state.index, state.page, state.expanded = index, 1, false
        elseif ev.act == "toggle" then
            if state.busy then return end
            state.index, state.page, state.expanded = index, 1, false
            local hide = not prefs.hidden[id]
            rejectedUntil[id] = nil
            prefs.hidden[id] = if hide then true else nil
            tern.kv.set(settingsKey, prefs)
            account.snapshot = nil
            account.status = if hide then "hidden" else "checking"
            local needsRead = not hide
            for _, other in accounts do
                if other.status == "duplicate" then
                    other.status = "checking"
                    needsRead = true
                end
            end
            if needsRead then return refresh() end
        elseif ev.act == "up" or ev.act == "down" then
            local target = index + (if ev.act == "up" then -1 else 1)
            if not accounts[target] then return end
            accounts[index], accounts[target] = accounts[target], account
            state.index, state.page, state.expanded = target, 1, false
            local order: { string } = {}
            for _, item in accounts do table.insert(order, item.id) end
            prefs.order = order
            tern.kv.set(settingsKey, prefs)
        elseif ev.row == "pages:" .. id and ev.act == "more" then
            if not state.expanded or account.status ~= "ok" or not data or #data.windows <= card.perPage then return end
            state.page = state.page % math.ceil(#data.windows / card.perPage) + 1
        elseif ev.act == "select" and state.expanded and data and account.status == "ok" and #data.windows > 1 then
            for _, w in data.windows do
                if id .. ":" .. card.key(w) == ev.row then
                    prefs.preferred[id] = card.key(w)
                    tern.kv.set(settingsKey, prefs)
                    account.preferred = prefs.preferred[id]
                    state.expanded = false
                    break
                end
            end
        end
        tern.chrome.refresh()
    end)
    refresh()
end

register("codex", "Codex", "provider-openai", "accounts", nil)
register("antigravity", "Antigravity", "provider-google-antigravity", "agyAccounts", "agyEnabled")
register("claude", "Claude", "provider-anthropic", "claudeAccounts", "claudeEnabled")
register("grok", "Grok", "provider-xai", "grokAccounts", "grokEnabled")
