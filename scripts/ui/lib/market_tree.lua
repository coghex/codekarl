-- Group market rows by their authored category paths. Input order is retained for
-- goods within each branch, so the caller can filter and sort them first.
local tree = {}

local function node(id)
  return {id = id, children = {}, by_id = {}, goods = {}, count = 0, price = 0, base = 0,
    balance = 0, balance_count = 0, low = nil, high = nil}
end

local function include(branch, row)
  local data = row.market
  branch.count = branch.count + 1
  branch.price = branch.price + data.price
  branch.base = branch.base + data.base
  if data.balance ~= nil then
    branch.balance = branch.balance + data.balance
    branch.balance_count = branch.balance_count + 1
  end
  if branch.low == nil or data.price < branch.low.market.price then branch.low = row end
  if branch.high == nil or data.price > branch.high.market.price then branch.high = row end
end

local function finish(branch)
  table.sort(branch.children, function(a, b) return a.id < b.id end)
  for _, child in ipairs(branch.children) do finish(child) end
  if branch.count > 0 then
    branch.price = branch.price / branch.count
    branch.base = branch.base / branch.count
  end
  branch.balance = branch.balance_count > 0 and branch.balance / branch.balance_count or nil
end

function tree.build(rows)
  local root = node(nil)
  for _, row in ipairs(rows) do
    local branch = root
    include(branch, row)
    for _, id in ipairs(row.market.path) do
      local child = branch.by_id[id]
      if child == nil then
        child = node(id)
        branch.by_id[id] = child
        branch.children[#branch.children + 1] = child
      end
      branch = child
      include(branch, row)
    end
    branch.goods[#branch.goods + 1] = row
  end
  finish(root)
  return root
end

return tree
