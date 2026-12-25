// @ref LLP 0037.000.001#41-keep-a-frequent-path-through-a-join — version
// control flow in an offline, linked Ibex module. LLVM provides block weights
// and SSA repair. Laser S selects copies and checks the projection back to the
// input. The tool rejects the entire result on a failed validation.
#include "routes.h"
#include "split.h"
#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <llvm/ADT/DenseMap.h>
#include <llvm/ADT/DenseSet.h>
#include <llvm/ADT/PostOrderIterator.h>
#include <llvm/ADT/STLExtras.h>
#include <llvm/ADT/SmallVector.h>
#include <llvm/Analysis/BlockFrequencyInfo.h>
#include <llvm/Analysis/BranchProbabilityInfo.h>
#include <llvm/Analysis/LoopInfo.h>
#include <llvm/Bitcode/BitcodeWriter.h>
#include <llvm/IR/CFG.h>
#include <llvm/IR/Dominators.h>
#include <llvm/IR/IntrinsicInst.h>
#include <llvm/IR/Module.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IRReader/IRReader.h>
#include <llvm/Support/FileSystem.h>
#include <llvm/Support/SourceMgr.h>
#include <llvm/Support/ToolOutputFile.h>
#include <llvm/Support/raw_ostream.h>
#include <llvm/Transforms/Utils/Cloning.h>
#include <llvm/Transforms/Utils/SSAUpdaterBulk.h>
#include <vector>
using namespace llvm;
namespace paths {
using U = uint32_t;
using N = uint64_t;
using B = BasicBlock;
using I = Instruction;
template <class V> using List = std::vector<V>;
static void need(bool v, const char *why) {
  if (!v) {
    errs() << "rejected " << why << "\n";
    exit(12);
  }
}
struct Totals {
  N words = 0, charged = 0, selected = 0, starts = 0, changed = 0, edges = 0,
    extra = 0, reachable = 0, proofs = 0, phis = 0;
  void report() {
    outs() << "words " << words << " copied " << charged << " blocks "
           << selected << " starts " << starts << " functions " << changed
           << " edges " << edges << " joins " << extra << " states "
           << reachable << " uses " << proofs << " incoming " << phis << "\n";
  }
};
struct Config {
  U divisor = 4, min = 4096, limit = 128;
};
static bool mayCopy(B &b, U limit) {
  if (b.isEntryBlock() || b.hasAddressTaken() || b.isEHPad() ||
      b.size() > limit || b.empty())
    return false;
  if (!isa<BranchInst, SwitchInst, ReturnInst>(b.getTerminator()))
    return false;
  for (auto &i : b) {
    if (isa<AllocaInst, VAArgInst, IndirectBrInst, LandingPadInst, CallBrInst,
            InvokeInst, FenceInst>(i) ||
        i.isEHPad() || i.getType()->isTokenTy())
      return false;
    if (auto *c = dyn_cast<CallBase>(&i)) {
      if (c->isInlineAsm() || c->cannotDuplicate() || c->isConvergent() ||
          c->isMustTailCall() || c->hasFnAttr(Attribute::ReturnsTwice) ||
          c->hasFnAttr(Attribute::NoMerge) || c->hasOperandBundles() ||
          !isa<CallInst>(c))
        return false;
    }
    if (i.getMetadata(LLVMContext::MD_noalias) ||
        i.getMetadata(LLVMContext::MD_alias_scope) ||
        i.getMetadata(LLVMContext::MD_invariant_group) ||
        i.getMetadata(LLVMContext::MD_loop))
      return false;
    if (auto *c = dyn_cast<IntrinsicInst>(&i)) {
      auto name = c->getCalledFunction()->getName();
      if (name.starts_with("llvm.experimental") ||
          name.contains("localescape") || name.contains("noalias") ||
          name.contains("invariant") || name.contains("stack") ||
          name.contains("coro") || name.contains("instrprof") ||
          name.contains("convergence"))
        return false;
    }
  }
  return true;
}
struct Blueprint {
  Function &f;
  List<B *> order;
  DenseMap<const B *, U> position;
  List<U> winners;
  U charged = 0;
  U id(B *b) const {
    auto it = position.find(b);
    need(it != position.end(), "block identity");
    return it->second;
  }
  bool chosen(U j) const { return winners[j] != 0; }
  explicit Blueprint(Function &fn, Totals &s, const Config &c) : f(fn) {
    U words = f.getInstructionCount();
    s.words += words;
    auto count = f.getEntryCount();
    if (!count || !count->getCount() || f.hasPersonalityFn() || f.hasGC() ||
        f.hasFnAttribute(Attribute::Naked) ||
        f.hasFnAttribute(Attribute::OptimizeNone) || f.getSubprogram() ||
        f.hasFnAttribute(Attribute::ReturnsTwice) ||
        f.hasFnAttribute(Attribute::Convergent))
      return;
    for (auto &b : f)
      if (b.hasAddressTaken() || b.isEHPad() ||
          !isa<BranchInst, SwitchInst, ReturnInst, UnreachableInst>(
              b.getTerminator()))
        return;
    if (f.size() >= INT32_MAX || words >= INT32_MAX)
      return;
    for (auto *b : ReversePostOrderTraversal<Function *>(&f)) {
      position[b] = order.size();
      order.push_back(b);
    }
    if (order.size() != f.size())
      return;
    DominatorTree dt(f);
    LoopInfo loops(dt);
    BranchProbabilityInfo probs(f, loops, nullptr, &dt);
    BlockFrequencyInfo volume(f, probs, loops);
    List<List<Incoming>> pred(order.size());
    // Accumulate repeated switch destinations once, including zero-weight
    // predecessors. Visit sources in increasing order. A profile can change
    // the cost of the decision, never the set of successors.
    for (U k = 0; k < order.size(); ++k) {
      auto *b = order[k];
      auto *end = b->getTerminator();
      auto n = volume.getBlockProfileCount(b).value_or(0);
      DenseMap<U, N> dest;
      for (U j = 0; j < end->getNumSuccessors(); ++j) {
        auto &flow = dest[id(end->getSuccessor(j))];
        N x = probs.getEdgeProbability(b, j).scale(n);
        flow += std::min<N>(x, UINT32_MAX - flow);
      }
      for (auto [d, value] : dest)
        pred[d].push_back({k + 1, U(value)});
    }
    List<Incoming> all;
    List<Block> blocks;
    winners.resize(order.size());
    for (U i = 0; i < order.size(); ++i) {
      U start = all.size();
      auto *b = order[i];
      all.insert(all.end(), pred[i].begin(), pred[i].end());
      if (all.size() >= INT32_MAX)
        return;
      blocks.push_back(
          {start, U(all.size()), mayCopy(*b, c.limit) ? U(b->size()) : 0u});
    }
    if (all.empty())
      return;
    U budget = words / c.divisor;
    U cost = select_paths(blocks.data(), blocks.size(), all.data(), all.size(),
                          budget, c.min, winners.data(), winners.size());
    need(cost <= budget, "excess budget");
    N sum = 0;
    // A selected predecessor already has two versions. Otherwise reserve
    // a second forward edge to keep the original block reachable.
    for (U i = 0; i < order.size(); ++i)
      if (chosen(i)) {
        U via = winners[i];
        need(via <= i && blocks[i].cost, "forbidden block");
        U forward = 0;
        N traffic = 0, flow = 0;
        for (auto item : pred[i]) {
          if (item.parent <= i)
            ++forward;
          if (item.parent == via)
            flow = item.count;
          traffic += item.count;
        }
        bool parent = chosen(via - 1);
        need((parent || forward >= 2) && flow >= c.min &&
                 traffic <= UINT32_MAX && 16 * flow >= 15 * traffic,
             "ineligible edge");
        sum += blocks[i].cost;
        ++s.selected;
        s.starts += !parent;
      }
    need(cost == sum, "cost");
    charged = cost;
    s.charged += cost;
    s.changed += bool(cost);
  }
};
// Preserve the original order and operands before rebuilding any PHI or edge.
// Instructions stay in the original block. A snapshot of the operands is
// necessary because the SSA updater rewrites the uses of those instructions.
struct Image {
  B *body;
  List<I *> ops;
  List<B *> dest;
  List<List<Value *>> input;
  DenseMap<PHINode *, DenseMap<B *, Value *>> phi;
  explicit Image(B *x) : body(x) {
    for (auto &j : *x) {
      ops.push_back(&j);
      auto &data = input.emplace_back();
      for (auto &op : j.operands())
        data.push_back(op);
      if (auto *p = dyn_cast<PHINode>(&j)) {
        auto &ent = phi[p];
        for (U k = 0; k < p->getNumIncomingValues(); ++k) {
          auto *b = p->getIncomingBlock(k);
          auto *v = p->getIncomingValue(k);
          need(!ent.contains(b) || ent.lookup(b) == v, "ambiguous phi");
          ent[b] = v;
        }
      }
    }
    auto *end = x->getTerminator();
    for (U j = 0; j < end->getNumSuccessors(); ++j)
      dest.push_back(end->getSuccessor(j));
  }
};
struct Instance {
  B *b;
  U source;
  List<I *> list;
  Instance(B *x, U own) : b(x), source(own) {
    for (auto &j : *x)
      list.push_back(&j);
  }
};
struct Route {
  Blueprint &plan;
  Totals &stats;
  List<Image> rows;
  List<Instance> spans;
  List<U> clone;
  DenseMap<B *, U> index;
  DenseMap<I *, I *> second;
  SmallVector<PHINode *> added;
  DenseSet<I *> joins;
  DenseSet<std::pair<B *, Value *>> seen;
  DenseMap<Value *, I *> describes;
  U size;
  Route(Blueprint &p, Totals &s) : plan(p), stats(s), size(p.order.size()) {
    rows.reserve(size);
    spans.reserve(2 * size);
    clone.resize(size);
    for (U j = 0; j < size; ++j) {
      auto *b = plan.order[j];
      index[b] = j;
      rows.emplace_back(b);
      spans.emplace_back(b, j);
    }
    for (U j = 0; j < size; ++j)
      if (plan.chosen(j)) {
        ValueToValueMapTy mapping;
        B *x = CloneBasicBlock(rows[j].body, mapping, ".route", &plan.f);
        index[x] = clone[j] = spans.size();
        auto &cp = spans.emplace_back(x, j);
        auto &row = rows[j];
        need(cp.list.size() == row.ops.size(), "copy length");
        for (auto [a, b] : zip(row.ops, cp.list)) {
          need(a->getType() == b->getType(), "copy type");
          if (!a->getType()->isVoidTy())
            second[a] = b;
        }
      }
  }
  U ordinal(B *x) const {
    auto it = index.find(x);
    need(it != index.end(), "unknown block");
    return it->second;
  }
  U owner(B *x) const { return spans[ordinal(x)].source; }
  // The original of a split parent still goes to the original successor.
  // Only the selected instance starts or extends the chain of copies.
  U destination(U origin, U actual, U dest) const {
    if (plan.winners[dest] == origin + 1 &&
        actual == (clone[origin] ? clone[origin] : origin))
      return clone[dest];
    return dest;
  }
  void reroute() {
    for (auto &span : spans) {
      for (auto &phi : span.b->phis())
        while (unsigned n = phi.getNumIncomingValues())
          phi.removeIncomingValue(n - 1, false);
    }
    for (U i = 0; i < spans.size(); ++i) {
      auto &span = spans[i];
      auto &base = rows[span.source];
      auto *end = span.b->getTerminator();
      for (U j = 0; j < base.dest.size(); ++j) {
        U dest = plan.id(base.dest[j]);
        auto &target = spans[destination(span.source, i, dest)];
        end->setSuccessor(j, target.b);
        ++stats.edges;
        for (U k = 0; k < target.list.size(); ++k) {
          auto *phi = dyn_cast<PHINode>(target.list[k]);
          if (!phi)
            break;
          auto *old = cast<PHINode>(rows[dest].ops[k]);
          auto *value = rows[dest].phi[old].lookup(base.body);
          need(value, "lost edge");
          phi->addIncoming(value, span.b);
        }
      }
    }
  }
  // A PHI reads a value at the end of the incoming block. Repair such uses
  // at that block, even when the PHI itself is in the definition's block.
  void update() {
    SSAUpdaterBulk updater;
    for (U i = 0; i < size; ++i)
      if (clone[i])
        for (auto *v : rows[i].ops)
          if (second.contains(v)) {
            auto *w = second.lookup(v);
            int number = -1;
            for (auto it = v->use_begin(); it != v->use_end();) {
              Use &u = *it++;
              I *user = dyn_cast<I>(u.getUser());
              need(user, "non-instruction user");
              B *k = user->getParent();
              if (auto *ph = dyn_cast<PHINode>(user))
                k = ph->getIncomingBlock(u);
              if (k == v->getParent())
                continue;
              if (k == w->getParent()) {
                u.set(w);
                continue;
              }
              if (number < 0) {
                number = updater.AddVariable("cross", v->getType());
                updater.AddAvailableValue(number, v->getParent(), v);
                updater.AddAvailableValue(number, w->getParent(), w);
              }
              updater.AddUse(number, &u);
            }
          }
    DominatorTree dom(plan.f);
    for (auto &s : spans)
      need(dom.isReachableFromEntry(s.b), "unreachable route");
    updater.RewriteAllUses(&dom, &added);
    for (auto *i : added)
      if (i)
        joins.insert(i);
    stats.extra += joins.size();
    need(!verifyFunction(plan.f, &errs()), "invalid SSA");
  }
  // The host verifies values independently of the SSA builder. Search backwards
  // through all predecessors to the last dynamic instance of the defining
  // block. A join owned by the SSA builder contributes its incoming edge, not
  // its name. Each version and each merge may describe only one original
  // value. This makes the visited pair (block, value) sufficient on cycles.
  void reaches(B *b, Value *expected, Value *value) {
    ++stats.proofs;
    if (isa<B>(expected)) {
      auto *x = dyn_cast<B>(value);
      need(x && owner(x) == plan.id(cast<B>(expected)), "label");
      return;
    }
    auto *old = dyn_cast<I>(expected);
    if (!old || !second.contains(old)) {
      need(value == expected, "ordinary value changed");
      return;
    }
    auto *copy = second.lookup(old);
    SmallVector<std::pair<B *, Value *>, 8> stack{{b, value}};
    while (!stack.empty()) {
      auto [at, v] = stack.pop_back_val();
      auto *inst = dyn_cast<I>(v);
      need(inst && (v == old || v == copy || joins.contains(inst)),
           "unrelated definition");
      auto [st, first] = describes.try_emplace(v, old);
      need(first || st->second == old, "join mixes definitions");
      if (at == old->getParent() || at == copy->getParent()) {
        need(v == (at == old->getParent() ? old : copy), "stale version");
        continue;
      }
      if (!seen.insert({at, v}).second)
        continue;
      ++stats.reachable;
      need(!pred_empty(at), "no reaching definition");
      if (inst->getParent() == at) {
        auto *phi = dyn_cast<PHINode>(inst);
        need(phi && joins.contains(inst), "not a merge");
        for (U k = 0; k < phi->getNumIncomingValues(); ++k)
          stack.push_back({phi->getIncomingBlock(k), phi->getIncomingValue(k)});
      } else
        for (B *p : predecessors(at))
          stack.push_back({p, v});
    }
  }
  void checkBody() {
    for (auto &span : spans) {
      auto &old = rows[span.source];
      U at = 0;
      for (auto &inst : *span.b) {
        if (joins.contains(&inst)) {
          need(isa<PHINode>(inst), "added operation");
          continue;
        }
        need(at < old.ops.size() && span.list[at] == &inst, "action order");
        I *orig = old.ops[at];
        if (auto *phi = dyn_cast<PHINode>(&inst)) {
          need(isa<PHINode>(orig) && orig->getType() == phi->getType(),
               "different phi");
          auto &legacy = old.phi[cast<PHINode>(orig)];
          for (U j = 0; j < phi->getNumIncomingValues(); ++j) {
            auto *bb = phi->getIncomingBlock(j), *p = rows[owner(bb)].body;
            auto *v = legacy.lookup(p);
            need(v, "phi origin");
            ++stats.phis;
            reaches(bb, v, phi->getIncomingValue(j));
          }
        } else {
          need(inst.isSameOperationAs(orig) &&
                   orig->getNumOperands() == old.input[at].size(),
               "different operation");
          if (orig != &inst) {
            auto *test = orig->clone();
            for (U j = 0; j < inst.getNumOperands(); ++j)
              test->setOperand(j, inst.getOperand(j));
            need(inst.isIdenticalTo(test), "different semantics");
            test->deleteValue();
          }
          for (U j = 0; j < inst.getNumOperands(); ++j)
            reaches(span.b, old.input[at][j], inst.getOperand(j));
        }
        ++at;
      }
      need(at == old.ops.size(), "missing action");
    }
  }
  // Encode a multiway branch by the ordered questions "is it slot j?".
  // Never merge equal destinations. A return has a terminal self transition.
  void certify() {
    List<U> start;
    N length = 0;
    for (auto &span : spans) {
      N n = rows[span.source].dest.size();
      start.push_back(length);
      length += n > 2 ? n - 1 : 1;
    }
    need(length < INT32_MAX, "graph too large");
    List<Link> before, after;
    List<U> owners;
    auto encode = [&](bool trial, List<Link> &r, U i) {
      auto &a = spans[i];
      auto &old = rows[a.source];
      U n = old.dest.size();
      auto *term = a.b->getTerminator();
      need(n == term->getNumSuccessors(), "width");
      auto address = [&](U k) -> U {
        return start[trial ? ordinal(term->getSuccessor(k))
                           : plan.id(old.dest[k])];
      };
      U count = n > 2 ? n - 1 : 1;
      for (U j = 0; j < count; ++j) {
        U op = start[a.source] + j;
        if (trial)
          owners.push_back(op);
        U yes = n ? address(j) : start[i],
          no = n < 2 ? yes
                     : (j == count - 1 ? address(n - 1) : start[i] + j + 1);
        r.push_back({op, yes, no});
      }
    };
    for (U j = 0; j < size; ++j)
      encode(false, before, j);
    for (U j = 0; j < spans.size(); ++j)
      encode(true, after, j);
    need(length == after.size() && before.size() == start[size],
         "linearization");
    need(routed(before.data(), before.size(), after.data(), after.size(),
                owners.data(), owners.size()),
         "control");
  }
};
static void convert(Blueprint &plan, Totals &s) {
  Route t(plan, s);
  t.reroute();
  t.update();
  t.certify();
  t.checkBody();
}
} // namespace paths
using namespace paths;
int main(int argc, char **argv) {
  if (argc < 3 || argc > 6) {
    errs()
        << "usage: versions input.bc output.bc [divisor [minimum [limit]]]\n";
    return 1;
  }
  Config c;
  U *options[] = {&c.divisor, &c.min, &c.limit};
  for (int i = 3; i < argc; ++i)
    need(!StringRef(argv[i]).getAsInteger(10, *options[i - 3]) &&
             *options[i - 3],
         "invalid policy");
  LLVMContext ctx;
  SMDiagnostic diag;
  auto m = parseIRFile(argv[1], diag, ctx);
  if (!m) {
    diag.print(argv[0], errs());
    return 2;
  }
  if (verifyModule(*m, &errs()))
    return 3;
  Totals s;
  for (auto &f : *m)
    if (!f.isDeclaration()) {
      Blueprint plan(f, s, c);
      if (plan.charged)
        convert(plan, s);
    }
  need(!verifyModule(*m, &errs()), "transformed module");
  s.report();
  std::error_code ec;
  ToolOutputFile file(argv[2], ec, sys::fs::OF_None);
  if (ec) {
    errs() << argv[2] << ": " << ec.message() << "\n";
    return 6;
  }
  WriteBitcodeToFile(*m, file.os());
  file.os().close();
  if (file.os().has_error()) {
    errs() << argv[2] << ": " << file.os().error().message() << "\n";
    file.os().clear_error();
    return 7;
  }
  file.keep();
}
