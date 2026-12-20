--!strict
local quota = require("./quota")
local api = require("./api")
type Account = quota.Account
type State = quota.State
local card = { perPage = 4 }

local function limits(state: State, account: Account, expanded: boolean, rows: { WidgetCardRow })
    local data = account.snapshot
    local selected = quota.representative(account)
    if not data or not selected then return end
    local count = #data.windows
    local current = account.status == "ok"
    local canChange = quota.canChange(account)
    table.insert(rows, { id = "limits:" .. account.id, label = if current then "하단 바" else "이전 결과",
        text = quota.limitName(state, selected) .. "  " .. quota.gauge(selected, 6),
        actions = if canChange then { { id = "limits", label = if expanded then "접기 ↑" else "변경" } } else nil })
    if not expanded or not canChange then return end
    local page, perPage = state.page, card.perPage
    local first = (page - 1) * perPage + 1
    for index = first, math.min(count, first + perPage - 1) do
        local w = data.windows[index]
        table.insert(rows, {
            id = account.id .. ":" .. quota.key(w), label = quota.limitName(state, w),
            text = quota.gauge(w, 6) .. (if selected == w then " · 표시 중" else ""),
            tone = if selected == w then "accent" else nil,
            actions = if selected ~= w and quota.remaining(w) ~= nil then { { id = "select", label = "바에 표시" } } else nil,
        })
    end
    if count > perPage then
        table.insert(rows, { id = "pages:" .. account.id, text = tostring(page) .. " / " .. tostring(math.ceil(count / perPage)),
            actions = { { id = "more", label = if page * perPage >= count then "처음 한도 ↶" else "다음 한도 →" } } })
    end
end

local function controls(state: State, rows: { WidgetCardRow })
    -- Leave room within 32 rows for dividers, an expanded picker and shared controls.
    local pageSize = 6
    local count = #state.accounts
    local first = math.floor((state.index - 1) / pageSize) * pageSize + 1
    local last = math.min(first + pageSize - 1, count)
    if state.renaming then
        table.insert(rows, { text = "위젯에서만 이름이 바뀝니다.", tone = "muted" })
        table.insert(rows, { text = "이름을 비우면 원래 이름으로 돌아갑니다.", tone = "muted" })
    elseif state.removing then
        table.insert(rows, { text = "로그아웃할 계정을 선택하세요.", tone = "warn" })
        table.insert(rows, { text = "새 탭에서 확인하기 전에는 변경되지 않습니다.", tone = "muted" })
    elseif count > 1 then
        table.insert(rows, { text = "하단 바에는 목록 순서대로 왼쪽부터 표시됩니다.", tone = "muted" })
    end
    for i = first, last do
        if i > first then
            table.insert(rows, { id = "divider", text = string.rep("─", 21), tone = "muted" })
        end
        local item = state.accounts[i]
        if state.renaming then
            table.insert(rows, { id = "rename:" .. item.id, label = item.label, text = "",
                actions = { { id = "rename", label = "이름 변경" } } })
            continue
        end
        if state.removing then
            table.insert(rows, { id = "remove:" .. item.id, label = item.label,
                text = if item.status == "profile_permissions" then "폴더 권한 확인" elseif state.busy then "조회 중" else "",
                actions = if state.busy or item.status == "profile_permissions" then nil else
                    { { id = "remove", label = "제거 확인 →" } } })
            continue
        end
        local actions: { WidgetCardButton } = {}
        if not state.busy then
            table.insert(actions, { id = "toggle", label = if item.status == "hidden" then "다시 표시" else "숨기기" })
        end
        if i > 1 then table.insert(actions, { id = "up", label = "↑" }) end
        if i < count then table.insert(actions, { id = "down", label = "↓" }) end
        local data = item.snapshot
        table.insert(rows, { id = "account:" .. item.id, label = item.label,
            text = if item.status == "ok" and data then quota.stamp(data.collected_at, "%H:%M") .. " 확인" else quota.message(state, item.status),
            tone = if item.status == "hidden" then "muted" else nil, actions = actions })
        if item.status ~= "checking" then limits(state, item, state.expanded == true and state.index == i, rows) end
    end
    if count > pageSize then
        local target = state.accounts[last % count + 1]
        table.insert(rows, { id = "account:" .. target.id, text = string.format("%d～%d / %d", first, last, count),
            actions = { { id = "list", label = if last == count then "처음 목록 ↶" else "다음 목록 →" } } })
    end
end

function card.content(state: State): WidgetView
    local name = if state.provider == "antigravity" then "AGY" else state.title
    if not state.enabled then
        local inactive: { WidgetCardRow } = {
            { id = "service", text = if state.single then state.spec.summary else state.title .. " 잔여 한도 확인",
                actions = { { id = "enable", label = "조회 켜기" } } },
        }
        if state.notice then table.insert(inactive, { text = state.notice, tone = "warn" }) end
        return { text = name .. " · 꺼짐", card = inactive }
    end
    local view = quota.summary(state)
    local rows: { WidgetCardRow } = {}
    view.card = rows
    if state.pending then
        table.insert(rows, { label = state.title, text = state.pending, tone = "accent" })
        table.insert(rows, { text = if state.pending == "이름 입력 중" then "Enter로 저장 · Esc로 취소" else "새 탭에서 마치면 목록을 갱신합니다.", tone = "muted" })
        return view
    elseif state.notice then
        table.insert(rows, { text = state.notice, tone = "warn" })
    end
    if state.issue then table.insert(rows, { id = "issue", text = quota.message(state, state.issue), tone = "warn" }) end
    local account = state.accounts[state.index]
    if not account and not state.issue then
        table.insert(rows, { text = if state.busy then "조회 중" elseif state.spec.manual then "새로고침으로 직접 조회하세요." else "다음 조회 대기 중" })
    elseif state.issue == "awaiting_statusline" and not state.managing then
        table.insert(rows, { text = "statusLine 명령을 설정하세요." })
        table.insert(rows, { text = if tern.runtime.os == "windows" then "collector.exe claude-statusline" else "collector claude-statusline" })
        table.insert(rows, { text = "첫 응답 후 한도가 표시됩니다.", tone = "muted" })
    end
    if not state.managing then
        quota.overview(state, rows)
        local actions: { WidgetCardButton } = {}
        if quota.canRefresh(state) then
            table.insert(actions, { id = "refresh", label = if state.statusLine then "↻ 다시 읽기" else "↻ 새로고침" })
        end
        table.insert(actions, { id = "settings", label = "⚙ 설정" })
        table.insert(rows, { id = "status", label = if state.busy then "조회 중" else nil, text = "", actions = actions })
        return view
    end
    if state.removing or state.renaming then
        table.insert(rows, { id = "status", label = state.title, text = if state.renaming then "표시 이름 변경" else "계정 제거",
            actions = { { id = "cancel", label = "취소" } } })
        controls(state, rows)
        return view
    end
    table.insert(rows, { id = "status", label = if state.single then "조회 설정" else "계정·하단 바 설정", text = if state.busy then "조회 중" else "",
        actions = { { id = "done", label = "✓ 완료" } } })
    if not state.busy and not state.single then
        local actions: { WidgetCardButton } = { { id = "add", label = "+ 계정 추가" } }
        if account then table.insert(actions, { id = "renameList", label = "이름 변경" }) end
        if account and not state.statusLine then
            table.insert(actions, { id = "removeList", label = "계정 제거" })
        end
        table.insert(rows, { id = "manage", text = if account then "" else state.title, tone = "accent", actions = actions })
    end
    if not state.busy then
        table.insert(rows, { id = "service", text = if state.statusLine then "상태줄 · 30초마다 확인" elseif state.spec.manual then "직접 조회"
            elseif state.spec.api and account and api.blocked(account.status) then "자동 조회 중지"
            elseif state.provider == "devinlocal" then "1시간마다 조회" else "자동 조회",
            actions = { { id = "disable", label = if state.statusLine then "표시 끄기" else "조회 끄기" } } })
    end
    if not account then return view end
    if state.single then
        if quota.canChange(account) then
            limits(state, account, state.expanded == true, rows)
        else
            quota.overview(state, rows)
        end
    else
        controls(state, rows)
    end
    return view
end

function card.render(state: State): WidgetView
    local view = card.content(state)
    local rows = view.card
    if not rows then return view end
    -- Reuse the overview row: Tern keeps 32 rows and at most three actions per row.
    local spec = state.spec
    local command = spec.login or spec.probe
    if command and (not state.enabled or state.issue == "login_required") then
        table.insert(rows, 1, { label = if spec.probe then "연결 확인" else "로그인", text = command, tone = "muted" })
    end
    local hint = spec.localHint or spec.note
    local account = state.accounts[1]
    if hint and (not state.enabled or state.issue or (spec.api and account and account.status ~= "ok" and account.status ~= "checking")) then
        if spec.api then
            table.insert(rows, 1, { text = "변수명은 Token Jar 설정에서 확인하세요.", tone = "muted" })
        else
            table.insert(rows, 1, { text = hint, tone = "muted" })
        end
    end
    if not state.enabled or state.managing or state.pending then
        table.insert(rows, { id = "footer", text = "" })
    end
    local footer = rows[#rows]
    local actions = footer.actions or {}
    table.insert(actions, 1, { id = "openSettings", label = "Token Jar" })
    footer.actions = actions
    for _, row in rows do
        if not row.actions then continue end
        for _, button in row.actions do
            button.label = "[ " .. button.label .. " ]"
        end
    end
    return view
end

return card
