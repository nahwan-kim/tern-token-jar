--!strict
-- Only the daemon writes account settings. Windows return names, not login data.
local card = require("./card")
local collect = require("./collector")
local verify = require("./platform")
type Account = card.Account
type Profile = { id: string, label: string, active: boolean }
type Settings = { order: { string }, hidden: { [string]: boolean? }, preferred: { [string]: string },
    signedOut: { [string]: number? }?, labels: { [string]: string? }? }

-- A local alias distinguishes sources without publishing a machine name.
local function register(provider: string, title: string, icon: string, settingsKey: string, enabledKey: string?)
    local remaining = provider == "antigravity" or provider == "grok"
    local claude = provider == "claude"
    local rawLabel = if claude then tern.kv.get("claudeDefaultLabel") else nil
    local defaultLabel = if type(rawLabel) == "string" and rawLabel:match("%S") and #rawLabel <= 200 then rawLabel else nil
    local prefs: Settings = tern.kv.get(settingsKey) or { order = {}, hidden = {}, preferred = {} }
    local labels: { [string]: string? } = prefs.labels or {}
    local original: { [string]: string } = {}
    -- Some CLIs keep a discoverable config folder after logout. A fresh login restores it.
    local signedOut: { [string]: number? } = prefs.signedOut or {}
    local state: card.State = { title = title, provider = provider,
        enabled = not enabledKey or tern.kv.get(enabledKey) == true,
        accounts = {}, index = 1, page = 1, busy = false, refreshAfter = 0 }
    local byId: { [string]: Account } = {}
    local schedule: TimerHandle? = nil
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
        byId = fresh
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
                byId = {}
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

    local function rename(target: Account, window: string?, cx: EffectCx)
        local key = "rename:" .. provider
        local started = tern.now()
        local token = tostring(started) .. ":" .. target.id
        local opened = pcall(function()
            tern.kv.set(key, { token = token, window = window, label = target.label, title = title })
            cx:open("tern-token-jar:rename/" .. provider, { window = window })
        end)
        if not opened then
            pcall(tern.kv.set, key, nil)
            state.notice = "이름 변경 창을 열지 못했습니다. 다시 시도하세요."
            tern.chrome.refresh()
            return
        end
        state.pending, state.notice = "이름 입력 중", nil
        tern.chrome.refresh()
        -- Only the host applies the window's answer to account preferences.
        local function receiveName()
            local ok, reply = pcall(tern.kv.get, key)
            if ok and reply and reply.token == token and not reply.done and tern.now() - started < 120000 then
                tern.timer(250, receiveName)
                return
            end
            state.pending = nil
            if #state.accounts == 0 then state.renaming = false end
            if not pcall(tern.kv.set, key, nil) or not ok then
                state.notice = "이름 변경 결과를 확인하지 못했습니다. 다시 시도하세요."
            elseif not reply or reply.token ~= token or not reply.done then
                state.notice = "이름 변경 시간이 지났습니다. 다시 선택하세요."
            elseif reply.value ~= nil then
                local id = target.id
                if byId[id] ~= target then
                    state.notice = "계정 목록이 변경됐습니다. 다시 선택하세요."
                else
                    local updated = table.clone(labels)
                    updated[id] = if reply.value == "" or reply.value == original[id] then nil else reply.value
                    local nextPrefs = table.clone(prefs)
                    nextPrefs.labels = updated
                    if pcall(tern.kv.set, settingsKey, nextPrefs) then
                        prefs, labels = nextPrefs, updated
                        target.label = labels[id] or original[id]
                        state.renaming = false
                    else
                        state.notice = "이름을 저장하지 못했습니다. 다시 시도하세요."
                    end
                end
            end
            tern.chrome.refresh()
        end
        tern.timer(250, receiveName)
    end

    -- Authentication stays inside a user-facing PTY. Only tab metadata and exit status reach us.
    local function manage(window: string?, target: Account?, cx: EffectCx)
        if window == nil then
            state.notice = "요청한 창을 찾지 못했습니다. 위젯을 다시 여세요."
            tern.chrome.refresh()
            return
        end
        if schedule then schedule:cancel(); schedule = nil end
        state.removing, state.expanded, state.notice = false, false, nil
        state.pending = if target then target.label .. " · 제거 확인 중" else "로그인 대기 중"
        tern.chrome.refresh()
        local function complete(problem: string?)
            state.pending, state.notice = nil, problem
            if not target then pcall(tern.kv.set, "addTab:" .. provider, nil) end
            if not problem and target then
                local id = target.id
                signedOut[id] = os.time()
                labels[id] = nil
                prefs.signedOut = signedOut
                byId[id], prefs.hidden[id], prefs.preferred[id] = nil, nil, nil
                local position = table.find(prefs.order, id)
                if position then table.remove(prefs.order, position) end
                tern.kv.set(settingsKey, prefs)
                local index = table.find(state.accounts, target)
                if index then table.remove(state.accounts, index) end
                state.index = math.clamp(state.index, 1, math.max(1, #state.accounts))
            end
            if not problem then
                table.clear(rejectedUntil)
                state.refreshAfter = 0
            end
            refresh()
        end
        local function launch(binary: string?)
            if not binary then return complete("수집기 파일과 설치 버전을 확인하세요.") end
            local args = { "tern", "new", "tab", "--json", "--window", window, "--cwd", tern.plugin.dir,
                "--", binary, "account", provider, if target then "remove" else "add" }
            if target then table.insert(args, target.id) end
            local function opened(result: ProcessResult)
                local ok, openedTab = pcall(tern.json.decode, result.stdout)
                if result.timed_out or result.status ~= 0 or not ok or type(openedTab) ~= "table"
                    or type(openedTab.block) ~= "number" or type(openedTab.tab) ~= "number" then
                    return complete("새 탭을 열지 못했습니다. tern 실행 경로를 확인하세요.")
                end
                local block = string.format("%.0f", openedTab.block)
                if not target then
                    -- Placement is optional; it must not interrupt the login completion callback.
                    local placed = pcall(function()
                        tern.kv.set("addTab:" .. provider, { window = window, tab = openedTab.tab, pane = openedTab.block, at = os.time() })
                        cx:open("tern-token-jar:add/" .. provider, { window = window })
                    end)
                    if not placed then cx:toast("warning", "계정 추가 탭을 맨 위로 옮기지 못했습니다.") end
                end
                local function ended(exit: ProcessResult)
                    if not exit.timed_out and exit.status == 0 then return complete(nil) end
                    complete("작업을 마치지 못했습니다. 새 탭과 로그인 상태를 확인하세요.")
                end
                local wait = { "tern", "wait", block, "--window", window, "--until", "exit", "--timeout", "600" }
                if not pcall(tern.process.run, wait, { timeout_ms = 605000 }, ended) then
                    complete("새 탭에서 마친 뒤 새로고침하세요.")
                end
            end
            if not pcall(tern.process.run, args, { timeout_ms = 10000 }, opened) then
                complete("tern 명령을 실행할 수 없습니다. 실행 경로를 확인하세요.")
            end
        end
        if not pcall(verify, launch) then complete("수집기 설치를 확인하세요.") end
    end

    local styles: { WidgetStyle } = { "text", "bar", "ring" }
    tern.chrome.widget(provider, {
        name = title,
        icon = icon,
        description = "계정별 잔여율을 나란히 표시합니다. 카드에서 한도와 초기화 시각을 확인하세요.",
        styles = styles,
        render = function() return card.render(state) end,
    })

    tern.on("widget_action", function(ev: WidgetActionEvent, cx: EffectCx)
        if ev.widget ~= provider then return end
        if state.pending then return end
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
                state.removing, state.renaming, state.notice = false, false, nil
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
            state.removing, state.renaming, state.notice = false, false, nil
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
        if state.removing or state.renaming then
            if ev.row == "status" and ev.act == "cancel" then
                state.removing, state.renaming, state.notice = false, false, nil
                tern.chrome.refresh()
                return
            elseif state.renaming and ev.act == "rename" then
                local id = ev.row:match("^rename:(.+)$")
                local target = if id then byId[id] else nil
                if target and table.find(state.accounts, target) then rename(target, ev.window, cx) end
                return
            elseif state.removing and ev.act == "remove" and not state.busy and not state.statusLine then
                local id = ev.row:match("^remove:(.+)$")
                local target = if id then byId[id] else nil
                if target and not signedOut[target.id] and target.status ~= "profile_permissions" then
                    manage(ev.window, target, cx)
                end
                return
            elseif ev.act ~= "list" then return end
        elseif ev.row == "manage" and not state.busy then
            if ev.act == "add" then return manage(ev.window, nil, cx) end
            if #state.accounts > 0 and (ev.act == "renameList" or (ev.act == "removeList" and not state.statusLine)) then
                state.renaming, state.removing = ev.act == "renameList", ev.act == "removeList"
                state.expanded, state.notice = false, nil
                tern.chrome.refresh()
            end
            return
        end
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
            if not card.canChange(account) then return end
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
                if id .. ":" .. card.key(w) == ev.row and (w.used_percent ~= nil or w.remaining_percent ~= nil) then
                    local updated = table.clone(prefs)
                    updated.preferred = table.clone(prefs.preferred)
                    updated.preferred[id] = card.key(w)
                    if pcall(tern.kv.set, settingsKey, updated) then
                        prefs = updated
                        account.preferred = updated.preferred[id]
                        state.expanded, state.notice = false, nil
                    else
                        state.notice = "하단 바 설정을 저장하지 못했습니다. 다시 선택하세요."
                    end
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
