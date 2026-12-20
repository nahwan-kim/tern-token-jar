--!strict
-- One writer for both the popup and the settings block. Login stays in the CLI.
local quota = require("./quota")
local card = require("./card")
local verify = require("./platform")
local api = require("./api")
type Account = quota.Account
export type Settings = { order: { string }, hidden: { [string]: boolean? }, preferred: { [string]: string },
    signedOut: { [string]: number? }?, labels: { [string]: string? }? }

type Store = {
    state: quota.State, settingsKey: string, prefs: Settings,
    original: { [string]: string }, byId: { [string]: Account },
    labels: { [string]: string? }, signedOut: { [string]: number? }, rejectedUntil: { [string]: number? },
    publish: () -> (), refresh: () -> (), stop: () -> (),
}

return function(store: Store)
    local state, prefs, settingsKey = store.state, store.prefs, store.settingsKey
    local provider, title = state.provider, state.title
    local original, byId, labels = store.original, store.byId, store.labels
    local signedOut, rejectedUntil = store.signedOut, store.rejectedUntil
    local refresh, publish = store.refresh, store.publish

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
            publish()
            return
        end
        state.pending, state.notice = "이름 입력 중", nil
        publish()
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
                        labels[id] = updated[id]
                        prefs.labels = labels
                        target.label = labels[id] or original[id]
                        state.renaming = false
                    else
                        state.notice = "이름을 저장하지 못했습니다. 다시 시도하세요."
                    end
                end
            end
            publish()
        end
        tern.timer(250, receiveName)
    end

    -- Authentication stays inside a user-facing PTY. Only tab metadata and exit status reach us.
    local function manage(window: string?, target: Account?, cx: EffectCx)
        if window == nil then
            state.notice = "요청한 창을 찾지 못했습니다. 위젯을 다시 여세요."
            publish()
            return
        end
        store.stop()
        state.removing, state.expanded, state.notice = false, false, nil
        state.pending = if target then target.label .. " · 제거 확인 중" else "로그인 대기 중"
        publish()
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
                if index then
                    state.accounts = table.clone(state.accounts)
                    table.remove(state.accounts, index)
                end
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
                if not pcall(tern.process.run, wait, { timeout_ms = 605000, env = api.mask() }, ended) then
                    complete("새 탭에서 마친 뒤 새로고침하세요.")
                end
            end
            if not pcall(tern.process.run, args, { timeout_ms = 10000, env = api.mask() }, opened) then
                complete("tern 명령을 실행할 수 없습니다. 실행 경로를 확인하세요.")
            end
        end
        if not pcall(verify, launch, api.mask()) then complete("수집기 설치를 확인하세요.") end
    end

    local function save(updated: Settings): boolean
        if not pcall(tern.kv.set, settingsKey, updated) then
            state.notice = "설정을 저장하지 못했습니다. 다시 선택하세요."
            publish()
            return false
        end
        state.notice = nil
        return true
    end

    return function(ev: WidgetActionEvent, cx: EffectCx, view: quota.State)
        if not view.managing then return end
        if view.removing or view.renaming then
            if ev.row == "status" and ev.act == "cancel" then
                view.removing, view.renaming, state.notice = false, false, nil
                publish()
                return
            elseif view.renaming and ev.act == "rename" then
                local id = ev.row:match("^rename:(.+)$")
                local target = if id then byId[id] else nil
                if target and table.find(state.accounts, target) then rename(target, ev.window, cx) end
                return
            elseif view.removing and ev.act == "remove" and not state.busy and not state.statusLine then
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
                view.renaming, view.removing = ev.act == "renameList", ev.act == "removeList"
                view.expanded, state.notice = false, nil
                publish()
            end
            return
        end
        local accounts = state.accounts
        local index = view.index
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
            if not quota.canChange(account) then return end
            view.expanded = not (view.expanded and view.index == index)
            view.index, view.page = index, 1
        elseif ev.act == "list" then
            view.index, view.page, view.expanded = index, 1, false
        elseif ev.act == "toggle" then
            if state.busy then return end
            view.index, view.page, view.expanded = index, 1, false
            local hide = not prefs.hidden[id]
            local updated = table.clone(prefs)
            updated.hidden = table.clone(prefs.hidden)
            updated.hidden[id] = if hide then true else nil
            if not save(updated) then return end
            prefs.hidden = updated.hidden
            rejectedUntil[id] = nil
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
            local updated = table.clone(prefs)
            local order: { string } = {}
            for _, item in accounts do table.insert(order, item.id) end
            order[index], order[target] = order[target], id
            updated.order = order
            if not save(updated) then return end
            prefs.order = order
            local reordered = table.clone(accounts)
            reordered[index], reordered[target] = reordered[target], account
            state.index = table.find(reordered, accounts[state.index]) or 1
            state.accounts, view.accounts = reordered, reordered
            view.index, view.page, view.expanded = target, 1, false
        elseif ev.row == "pages:" .. id and ev.act == "more" then
            if not view.expanded or account.status ~= "ok" or not data or #data.windows <= card.perPage then return end
            view.page = view.page % math.ceil(#data.windows / card.perPage) + 1
        elseif ev.act == "select" and view.expanded and data and account.status == "ok" and #data.windows > 1 then
            for _, w in data.windows do
                if id .. ":" .. quota.key(w) == ev.row and (w.used_percent ~= nil or w.remaining_percent ~= nil) then
                    local updated = table.clone(prefs)
                    updated.preferred = table.clone(prefs.preferred)
                    updated.preferred[id] = quota.key(w)
                    if not save(updated) then return end
                    prefs.preferred = updated.preferred
                    account.preferred = updated.preferred[id]
                    view.expanded = false
                    break
                end
            end
        end
        publish()
    end
end
