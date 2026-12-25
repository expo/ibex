// @ref LLP 0037.000.001#39-select-paths-after-linking — offline LLVM 22
// adapter. Only for the closed, single-threaded, profiled Ibex application
// module. The host reads the IR and materializes copies. Laser S chooses the
// program.
#include "horizon.h"
#include <algorithm>
#include <cstdint>
#include <llvm/ADT/DenseMap.h>
#include <llvm/ADT/SmallPtrSet.h>
#include <llvm/Analysis/BlockFrequencyInfo.h>
#include <llvm/Analysis/BranchProbabilityInfo.h>
#include <llvm/Analysis/LoopInfo.h>
#include <llvm/Bitcode/BitcodeWriter.h>
#include <llvm/IR/CFG.h>
#include <llvm/IR/Dominators.h>
#include <llvm/IR/IRBuilder.h>
#include <llvm/IR/Intrinsics.h>
#include <llvm/IR/Module.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IRReader/IRReader.h>
#include <llvm/Support/FileSystem.h>
#include <llvm/Support/SourceMgr.h>
#include <llvm/Support/ToolOutputFile.h>
#include <llvm/Transforms/Utils/BasicBlockUtils.h>
#include <llvm/Transforms/Utils/Cloning.h>
#include <vector>

using namespace llvm;

namespace {
using Counts = std::vector<uint32_t>;

bool repeatable(const Instruction &i) {
  if (auto *load = dyn_cast<LoadInst>(&i))
    return load->isSimple();
  if (isa<PHINode, BranchInst, SwitchInst>(i))
    return true;
  if (auto *c = dyn_cast<CallInst>(&i)) {
    if (!c->doesNotAccessMemory() || !c->doesNotThrow() || !c->willReturn() ||
        c->isConvergent())
      return false;
    switch (c->getIntrinsicID()) {
    case Intrinsic::abs:
    case Intrinsic::fabs:
    case Intrinsic::fshl:
    case Intrinsic::bswap:
    case Intrinsic::smin:
    case Intrinsic::smax:
    case Intrinsic::umin:
    case Intrinsic::umax:
    case Intrinsic::ctlz:
    case Intrinsic::uadd_with_overflow:
      return true;
    default:
      return false;
    }
  }
  return isa<BinaryOperator, UnaryOperator, CastInst, CmpInst,
             GetElementPtrInst, SelectInst, InsertValueInst, ExtractValueInst,
             ExtractElementInst, InsertElementInst, ShuffleVectorInst>(i) &&
         !i.mayReadOrWriteMemory() && !i.mayHaveSideEffects();
}

bool ordinary(const CallInst &c) {
  return !c.isInlineAsm() && !c.isMustTailCall() && !c.isConvergent() &&
         !c.hasOperandBundles() && !c.cannotDuplicate() && !c.cannotMerge() &&
         !c.hasFnAttr(Attribute::ReturnsTwice);
}

bool eligible(Function &f) {
  if (f.isDeclaration() || f.isVarArg() || f.isInterposable() ||
      !f.isDSOLocal() || !f.doesNotThrow() || f.hasPersonalityFn() ||
      f.hasGC() || f.hasPrefixData() || f.hasPrologueData() || f.hasComdat() ||
      f.hasSection() || f.hasAddressTaken() || f.getSubprogram() ||
      f.getMetadata(LLVMContext::MD_type))
    return false;
  if (f.getCallingConv() != CallingConv::C &&
      f.getCallingConv() != CallingConv::Fast &&
      f.getCallingConv() != CallingConv::PreserveMost)
    return false;
  for (auto a :
       {Attribute::NoDuplicate, Attribute::NoMerge, Attribute::Naked,
        Attribute::ReturnsTwice, Attribute::NoReturn, Attribute::StrictFP,
        Attribute::Convergent, Attribute::AlwaysInline, Attribute::Cold,
        Attribute::OptimizeNone, Attribute::OptimizeForSize, Attribute::MinSize,
        Attribute::PresplitCoroutine})
    if (f.hasFnAttribute(a))
      return false;
  auto *r = f.getReturnType();
  auto *pair = dyn_cast<ArrayType>(r);
  if (!r->isIntOrPtrTy() && !(pair && pair->getNumElements() == 2 &&
                              pair->getElementType()->isIntegerTy(64)))
    return false;
  for (Attribute attr : f.getAttributes().getRetAttrs()) {
    if (attr.isStringAttribute())
      return false;
    switch (attr.getKindAsEnum()) {
    case Attribute::NoUndef:
    case Attribute::Range:
    case Attribute::ZExt:
    case Attribute::SExt:
      break;
    default:
      return false;
    }
  }
  for (Argument &a : f.args()) {
    if (!a.getType()->isIntOrPtrTy() || !a.hasAttribute(Attribute::NoUndef))
      return false;
    for (Attribute attr : f.getAttributes().getParamAttrs(a.getArgNo())) {
      if (attr.isStringAttribute())
        return false;
      switch (attr.getKindAsEnum()) {
      case Attribute::NoUndef:
      case Attribute::Captures:
      case Attribute::ReadNone:
      case Attribute::ReadOnly:
      case Attribute::WriteOnly:
      case Attribute::NonNull:
      case Attribute::Range:
      case Attribute::Alignment:
      case Attribute::Dereferenceable:
      case Attribute::DereferenceableOrNull:
      case Attribute::ZExt:
      case Attribute::SExt:
        break;
      default:
        return false;
      }
    }
  }
  for (BasicBlock &b : f) {
    if (b.hasAddressTaken() ||
        !isa<BranchInst, SwitchInst, ReturnInst>(b.getTerminator()))
      return false;
    for (Instruction &i : b) {
      if (isa<AllocaInst, VAArgInst, FenceInst>(i) || i.isAtomic() ||
          i.isVolatile() || i.getMetadata(LLVMContext::MD_noalias) ||
          i.getMetadata(LLVMContext::MD_alias_scope))
        return false;
      if (auto *c = dyn_cast<CallInst>(&i))
        if (!ordinary(*c) || c->getCalledFunction() == &f ||
            (c->getIntrinsicID() != Intrinsic::not_intrinsic && !repeatable(i)))
          return false;
    }
  }
  return true;
}

uint32_t limit(uint64_t n) { return std::min<uint64_t>(n, UINT32_MAX); }

struct Site {
  CallInst *call;
  uint32_t visits;
};
struct Plan {
  Function *target;
  Counts mask;
  uint32_t cost = 0;
  std::vector<Site> sites;
  std::vector<Site> selected;
  Function *copy = nullptr;
};

struct Profile {
  DominatorTree dom;
  LoopInfo loops;
  BranchProbabilityInfo edges;
  BlockFrequencyInfo blocks;
  explicit Profile(Function &f)
      : dom(f), loops(dom), edges(f, loops, nullptr, &dom),
        blocks(f, edges, loops) {}
  uint32_t count(BasicBlock &b) const {
    return limit(blocks.getBlockProfileCount(&b).value_or(0));
  }
};

void candidates(Plan &plan, Profile &prof) {
  Function &f = *plan.target;
  Counts starts{0}, dest, flow, effects, words, returns;
  std::vector<uint64_t> weight;
  DenseMap<BasicBlock *, uint32_t> id;
  for (auto &b : f)
    id.try_emplace(&b, id.size());
  for (BasicBlock &b : f) {
    auto *end = b.getTerminator();
    returns.push_back(isa<ReturnInst>(end));
    words.push_back(b.size());
    effects.push_back(!llvm::all_of(b, repeatable));
    for (unsigned j = 0; j < end->getNumSuccessors(); ++j) {
      auto *to = end->getSuccessor(j);
      dest.push_back(id.at(to));
      auto freq = prof.edges.getEdgeProbability(&b, j).scale(prof.count(b));
      flow.push_back(limit(freq));
      auto arrivals = prof.count(*to);
      weight.push_back(end->getNumSuccessors() == 1
                           ? arrivals
                           : std::min(arrivals, flow.back()));
    }
    starts.push_back(dest.size());
  }
  Counts level(f.size());
  plan.mask.resize(f.size());
  plan.cost = select_paths(
      starts.data(), starts.size(), dest.data(), dest.size(), weight.data(),
      weight.size(), effects.data(), effects.size(), flow.data(), flow.size(),
      words.data(), words.size(), returns.data(), returns.size(),
      prof.count(f.getEntryBlock()), level.data(), level.size(),
      plan.mask.data(), plan.mask.size());
}

// Reverse the *actual* graph. This check needs neither edge weights nor the
// states computed by the forward pass. Paths through a join include all arms.
bool canRestart(BasicBlock *again, Function &copy) {
  SmallPtrSet<BasicBlock *, 32> seen;
  SmallVector<BasicBlock *> todo{again};
  while (!todo.empty()) {
    for (BasicBlock *pred : predecessors(todo.pop_back_val())) {
      if (!seen.insert(pred).second)
        continue;
      if (!llvm::all_of(*pred, repeatable))
        return false;
      todo.push_back(pred);
    }
  }
  return seen.contains(&copy.getEntryBlock());
}

// Compare the retained graph with the original. LLVM can delete PHI
// operands in any order, so look them up by original predecessor.
bool matches(Function &f, Function &copy, BasicBlock *again,
             ValueToValueMapTy &map,
             const SmallPtrSetImpl<BasicBlock *> &keep) {
  if (copy.getFunctionType() != f.getFunctionType() ||
      copy.getCallingConv() != f.getCallingConv() ||
      copy.getAttributes().getRetAttrs() != f.getAttributes().getRetAttrs() ||
      &copy.getEntryBlock() != map.lookup(&f.getEntryBlock()) ||
      copy.size() != keep.size() + 1 || again->size() != 2)
    return false;
  auto *call = dyn_cast<CallInst>(&again->front());
  auto *ret = dyn_cast<ReturnInst>(again->getTerminator());
  if (!ret || !call || call->getCalledFunction() != &f || !call->isTailCall() ||
      call->getCallingConv() != f.getCallingConv() ||
      call->arg_size() != f.arg_size() ||
      call->getAttributes().getRetAttrs() != f.getAttributes().getRetAttrs() ||
      ret->getReturnValue() != call)
    return false;
  for (Argument &a : copy.args()) {
    unsigned k = a.getArgNo();
    if (&a != call->getArgOperand(k) || &a != map.lookup(f.getArg(k)) ||
        call->getAttributes().getParamAttrs(k) !=
            f.getAttributes().getParamAttrs(k) ||
        copy.getAttributes().getParamAttrs(k) !=
            f.getAttributes().getParamAttrs(k))
      return false;
  }
  auto translate = [&](Value *v) -> Value * {
    if (isa<Constant>(v))
      return v;
    if (auto *b = dyn_cast<BasicBlock>(v); b && !keep.contains(b))
      return again;
    return map.lookup(v);
  };
  for (BasicBlock *b : keep) {
    auto *bb = dyn_cast_or_null<BasicBlock>(translate(b));
    if (!bb || bb->size() != b->size())
      return false;
    auto it = bb->begin();
    for (Instruction &src : *b) {
      auto &dst = *it++;
      if (translate(&src) != &dst)
        return false;
      if (auto *phi = dyn_cast<PHINode>(&src)) {
        auto *cur = dyn_cast<PHINode>(&dst);
        if (!cur || cur->getType() != src.getType())
          return false;
        unsigned n = 0;
        for (unsigned j = 0; j < phi->getNumIncomingValues(); ++j) {
          auto *p = phi->getIncomingBlock(j);
          if (!keep.contains(p))
            continue;
          auto *from = dyn_cast_or_null<BasicBlock>(translate(p));
          if (!from || cur->getBasicBlockIndex(from) < 0 ||
              cur->getIncomingValueForBlock(from) !=
                  translate(phi->getIncomingValue(j)))
            return false;
          ++n;
        }
        if (n != cur->getNumIncomingValues())
          return false;
      } else {
        if (!src.isSameOperationAs(&dst) ||
            !src.hasSameSubclassOptionalData(&dst) ||
            src.getNumOperands() != dst.getNumOperands())
          return false;
        for (unsigned j = 0; j < src.getNumOperands(); ++j)
          if (translate(src.getOperand(j)) != dst.getOperand(j))
            return false;
      }
    }
  }
  return canRestart(again, copy);
}

bool materialize(Plan &plan, bool share) {
  Function &f = *plan.target;
  SmallPtrSet<BasicBlock *, 32> keep;
  unsigned cur = 0, cost = 2;
  for (auto &b : f)
    if (plan.mask[cur++]) {
      keep.insert(&b);
      cost += b.size();
    }
  if (cost != plan.cost || !keep.contains(&f.getEntryBlock()))
    return false;
  ValueToValueMapTy map;
  Function *g = CloneFunction(&f, map);
  g->setName(f.getName() + ".prefix");
  g->setLinkage(GlobalValue::InternalLinkage);
  g->setVisibility(GlobalValue::DefaultVisibility);
  g->setDSOLocal(true);
  g->removeFnAttr(Attribute::NoInline);
  g->removeFnAttr(Attribute::InlineHint);
  g->addFnAttr(share ? Attribute::NoInline : Attribute::AlwaysInline);
  auto *again = BasicBlock::Create(f.getContext(), "again", g);
  IRBuilder<> builder(again);
  SmallVector<Value *> args;
  for (auto &a : g->args())
    args.push_back(&a);
  auto *retry = builder.CreateCall(&f, args);
  // Keep Apple arm64 extension and range attributes. Only the callee
  // retains definition attributes such as stack probing and inline policy.
  SmallVector<AttributeSet> params;
  for (auto &a : f.args())
    params.push_back(f.getAttributes().getParamAttrs(a.getArgNo()));
  retry->setAttributes(AttributeList::get(
      f.getContext(), AttributeSet(), f.getAttributes().getRetAttrs(), params));
  retry->setCallingConv(f.getCallingConv());
  retry->setTailCallKind(CallInst::TCK_Tail);
  builder.CreateRet(retry);
  SmallVector<BasicBlock *> dead;
  for (auto &b : f) {
    auto *copied = cast<BasicBlock>(map.lookup(&b));
    if (!keep.contains(&b)) {
      dead.push_back(copied);
      continue;
    }
    auto *end = b.getTerminator();
    for (unsigned j = 0; j < end->getNumSuccessors(); ++j)
      if (!keep.contains(end->getSuccessor(j)))
        copied->getTerminator()->setSuccessor(j, again);
  }
  DeleteDeadBlocks(dead, nullptr, true);
  if (verifyFunction(*g, &errs()) || !matches(f, *g, again, map, keep))
    return false;
  plan.copy = g;
  return true;
}

uint64_t traffic(ArrayRef<Site> sites) {
  uint64_t n = 0;
  for (auto &s : sites)
    n += s.visits;
  return n;
}

bool choose(std::vector<Plan> &plans, uint32_t budget, bool share) {
  struct Item {
    Plan *owner;
    ArrayRef<Site> sites;
  };
  Counts costs, visits;
  std::vector<Item> items;
  for (auto &p : plans) {
    auto add = [&](ArrayRef<Site> sites) {
      items.push_back({&p, sites});
      costs.push_back(p.cost);
      visits.push_back(limit(traffic(sites)));
    };
    if (!p.cost || p.sites.empty())
      continue;
    if (share)
      add(p.sites);
    else
      for (auto &s : p.sites)
        add(ArrayRef<Site>(&s, 1));
  }
  Counts order(items.size());
  if (items.size() > 4096 ||
      !select_calls(costs.data(), costs.size(), visits.data(), visits.size(),
                    budget, order.data(), order.size()))
    return false;
  uint32_t room = budget;
  for (size_t i = 0; i < items.size(); ++i)
    if (order[i]) {
      if (costs[i] > room || visits[i] < 4096)
        return false;
      room -= costs[i];
      auto &p = *items[i].owner;
      p.selected.insert(p.selected.end(), items[i].sites.begin(),
                        items[i].sites.end());
    }
  outs() << "candidates " << items.size() << " budget " << budget << " used "
         << budget - room << "\n";
  return true;
}

bool run(Module &m, bool share, uint32_t divisor) {
  std::vector<Plan> plans;
  DenseMap<Function *, unsigned> index;
  uint64_t total = 0;
  for (auto &f : m) {
    uint32_t n = f.getInstructionCount();
    total += n;
    auto count = f.getEntryCount();
    if (n >= 12 && n <= 6500 && count && count->getCount() >= 4096 &&
        count->getCount() < UINT32_MAX && eligible(f)) {
      index.try_emplace(&f, plans.size());
      Plan p{};
      p.target = &f;
      plans.push_back(std::move(p));
    }
  }
  for (auto &f : m) {
    if (f.isDeclaration() || !f.getEntryCount())
      continue;
    Profile prof(f);
    if (index.contains(&f))
      candidates(plans[index.at(&f)], prof);
    for (auto &b : f) {
      auto visits = prof.count(b);
      if (visits < 4096)
        continue;
      for (auto &i : b) {
        auto *c = dyn_cast<CallInst>(&i);
        if (!c)
          continue;
        auto *g = c->getCalledFunction();
        if (!g || g == &f || !index.contains(g) ||
            g->getFunctionType() != c->getFunctionType() ||
            g->getCallingConv() != c->getCallingConv() || !ordinary(*c) ||
            c->getAttributes().hasFnAttr(Attribute::NoInline))
          continue;
        plans[index.at(g)].sites.push_back({c, visits});
      }
    }
  }
  // A block-frequency estimate can exceed the actual profile by orders
  // of magnitude on a large control-flow graph. Limit each group to the
  // recorded number of entries before comparing it with other callees.
  for (auto &p : plans) {
    if (!p.cost || p.sites.empty())
      continue;
    uint32_t entry = p.target->getEntryCount()->getCount();
    Counts weights;
    for (auto s : p.sites)
      weights.push_back(s.visits);
    if (weights.size() > 4096 ||
        !apportion(entry, weights.data(), weights.size()))
      return false;
    uint64_t remaining = entry;
    size_t j = 0;
    for (auto &s : p.sites) {
      auto v = weights[j++];
      if (v > s.visits || v > remaining || (s.visits > entry && v != 0))
        return false;
      remaining -= v;
      s.visits = v;
    }
    llvm::erase_if(p.sites, [](Site s) { return s.visits == 0; });
  }
  if (!choose(plans, limit(total / divisor), share))
    return false;
  // Copy everything before redirecting a single call. Both the copied
  // path and its restart still call the original nested functions.
  for (auto &p : plans)
    if (!p.selected.empty() && !materialize(p, share)) {
      errs() << "inconsistent path for " << p.target->getName() << "\n";
      return false;
    }
  unsigned copies = 0, siteCount = 0;
  uint64_t hits = 0;
  for (auto &p : plans)
    if (p.copy) {
      auto n = traffic(p.selected);
      uint64_t entry = p.target->getEntryCount()->getCount();
      if (n > entry)
        return false;
      p.copy->setEntryCount(n);
      p.target->setEntryCount(entry - n);
      for (auto s : p.selected) {
        if (s.call->getCalledFunction() != p.target)
          return false;
        s.call->setCalledFunction(p.copy);
      }
      ++copies;
      siteCount += p.selected.size();
      hits += n;
      outs() << "helper " << p.target->getName() << " " << p.cost << " "
             << p.target->getInstructionCount() << " " << p.selected.size()
             << " " << n << "\n";
    }
  outs() << "eligible " << plans.size() << " copies " << copies << " sites "
         << siteCount << " visits " << hits << "\n";
  return !verifyModule(m, &errs());
}
} // namespace

int main(int argc, char **argv) {
  uint32_t divisor = 0;
  if (argc != 5 ||
      (StringRef(argv[3]) != "inline" && StringRef(argv[3]) != "shared") ||
      StringRef(argv[4]).getAsInteger(10, divisor) || divisor == 0) {
    errs() << "usage: horizon input.bc output.bc inline|shared divisor\n";
    return 1;
  }
  LLVMContext ctx;
  SMDiagnostic diag;
  auto m = parseIRFile(argv[1], diag, ctx);
  if (!m) {
    diag.print(argv[0], errs());
    return 2;
  }
  if (!m->getTargetTriple().isAArch64() || verifyModule(*m, &errs()) ||
      !run(*m, StringRef(argv[3]) == "shared", divisor))
    return 3;
  std::error_code error;
  ToolOutputFile out(argv[2], error, sys::fs::OF_None);
  if (error) {
    errs() << error.message() << "\n";
    return 4;
  }
  WriteBitcodeToFile(*m, out.os());
  out.os().close();
  if (out.os().has_error())
    return 5;
  out.keep();
  return 0;
}
