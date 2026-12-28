--!strict
-- Absolute counters have neither a denominator nor a percentage bar.
export type Counter = { reviews: number?, billing: boolean?, ends_on: string?, unit: string?, amount: number? }
local metrics = {}

local labels: { [string]: string } = {
    free = "무료 한도", agent = "Agent", orb = "Orb", other = "기타 사용량", credits = "크레딧",
    extra_usage = "추가 사용량", plan = "요금제", primary = "기본", secondary = "추가",
    bonus = "보너스", monthly = "월간", daily = "일간", weekly = "주간", five_hour = "5시간",
    messages = "메시지", actions = "작업",
}

function metrics.period(slot: string, m: number?): string
    if not m then return labels[slot] or "기타" end
    if m == 10080 then return "주간" end
    if m % 1440 == 0 then return tostring(m / 1440) .. "일" end
    if m % 60 == 0 then return tostring(m / 60) .. "시간" end
    return tostring(m) .. "분"
end

function metrics.digits(n: number): string
    local text = string.format("%.0f", n):reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "")
    return text
end

-- Eight significant digits without an exponent or binary rounding noise.
function metrics.decimal(n: number): string
    if n % 1 == 0 then return tostring(n) end
    local places = math.clamp(7 - math.floor(math.log10(math.abs(n))), 2, 12)
    local text = string.format("%." .. places .. "f", n):gsub("0+$", ""):gsub("%.$", "")
    return if text == "-0" then "0" else text
end

function metrics.text(data: Counter): string?
    if data.reviews then return "리뷰 " .. tostring(data.reviews) .. "건" end
    local n = data.amount
    if not n then return nil end
    if data.unit == "tokens24" then return metrics.digits(n) .. " 토큰" end
    if data.unit == "usd30" then return if n > 0 and n < 0.01 then "<$0.01" else string.format("$%.2f", n) end
    return metrics.decimal(n) .. " 크레딧"
end

function metrics.rows(data: Counter, rows: { WidgetCardRow }): boolean
    local text = metrics.text(data)
    if not text then return false end
    local label = if data.unit == "tokens24" then "최근 24시간" elseif data.unit == "usd30" then "최근 30일"
        elseif data.reviews then "이번 주기" else "남은 양"
    table.insert(rows, { label = label, text = text, tone = "accent" })
    if data.billing ~= nil then
        table.insert(rows, { label = "사용량 과금", text = if data.billing then "켜짐" else "꺼짐" })
    end
    if data.ends_on then table.insert(rows, { label = "초기화", text = data.ends_on, tone = "muted" }) end
    return true
end

return metrics
