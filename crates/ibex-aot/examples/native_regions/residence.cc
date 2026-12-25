// @ref LLP 0037.000.001#47-solve-pointer-origins-across-loops — closed arm64
// Ibex modules only. Read optimized LLVM 22 IR. Print (instruction ordinal,
// access, location). No assumption is installed in the input or in the shipping
// compiler. The demand mode traces what feeds each class of work in a run.
#include "demand.h"
#include "origins.h"
#include "storage.h"
#include <cstdint>
#include <llvm/ADT/ArrayRef.h>
#include <llvm/ADT/DenseMap.h>
#include <llvm/ADT/DenseSet.h>
#include <llvm/ADT/STLExtras.h>
#include <llvm/ADT/SmallVector.h>
#include <llvm/Analysis/ValueTracking.h>
#include <llvm/IR/CFG.h>
#include <llvm/IR/Constants.h>
#include <llvm/IR/InlineAsm.h>
#include <llvm/IR/Instructions.h>
#include <llvm/IR/Module.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IRReader/IRReader.h>
#include <llvm/Support/Endian.h>
#include <llvm/Support/MemoryBuffer.h>
#include <llvm/Support/SourceMgr.h>
#include <llvm/Support/raw_ostream.h>
#include <llvm/TargetParser/Triple.h>
#include <vector>

namespace {
using namespace llvm;
using U = uint32_t;
constexpr U unsupported = 4;
// These are Clang's struct-path tags for the ABI in dispatch_abi.h.
// Matching a string in an unrelated module has no such meaning.
inline Base field(Instruction *i) {
  auto *desc = i->getMetadata(LLVMContext::MD_tbaa);
  if (!desc || desc->getNumOperands() != 3)
    return {};
  auto *obj = dyn_cast_or_null<MDNode>(desc->getOperand(0).get());
  auto *off = mdconst::dyn_extract<ConstantInt>(desc->getOperand(2));
  if (!obj || !off || obj->getNumOperands() < 3 ||
      off->getValue().getActiveBits() > 31)
    return {};
  auto *name = dyn_cast_or_null<MDString>(obj->getOperand(0).get());
  if (!name)
    return {};
  U type = name->getString() == "VmState"     ? 1
           : name->getString() == "CallFrame" ? 2
                                              : 0;
  return Base{type, U(off->getZExtValue())};
}

inline bool plainPointer(Value *v) {
  return v && v->getType()->isPointerTy() &&
         v->getType()->getPointerAddressSpace() == 0;
}

inline bool exact(Function *f) {
  return f && !f->isDeclaration() && f->isDefinitionExact() &&
         f->isDSOLocal() && !f->isVarArg() &&
         !f->hasFnAttribute(Attribute::Naked);
}

inline bool plainCall(CallInst *c, Function *f) {
  return c && c->getCalledFunction() == f &&
         c->getFunctionType() == f->getFunctionType() &&
         c->getCallingConv() == f->getCallingConv() &&
         !c->hasOperandBundles() && !c->isMustTailCall();
}

class OriginGraph {
  std::vector<Value *> nodes;
  DenseMap<Value *, U> ids;
  std::vector<U> sources, labels;
  std::vector<OriginEdge> edges;

  U key(Value *x) {
    auto ins = ids.try_emplace(x, nodes.size());
    if (ins.second)
      nodes.push_back(x);
    return ins.first->second;
  }
  // Nodes are numbered on first use. The caller drains the growing
  // vector iteratively, including pointers from as yet unvisited bodies.
  U visit(Value *x, U id, bool cross) {
    if (!plainPointer(x))
      return unsupported;
    if (auto *l = dyn_cast<LoadInst>(x)) {
      auto base = field(l);
      U s = l->isSimple() ? ::loaded(&base) : 0;
      return s ? s : unsupported;
    }
    SmallVector<Value *> parents;
    if (auto *g = dyn_cast<GetElementPtrInst>(x)) {
      if (!g->isInBounds())
        return unsupported;
      parents.push_back(g->getPointerOperand());
    } else if (auto *s = dyn_cast<SelectInst>(x)) {
      parents.push_back(s->getTrueValue());
      parents.push_back(s->getFalseValue());
    } else if (auto *p = dyn_cast<PHINode>(x)) {
      for (auto &arm : p->incoming_values())
        parents.push_back(arm.get());
    } else if (auto *a = dyn_cast<Argument>(x); cross && a) {
      auto *f = a->getParent();
      U arg = a->getArgNo();
      if (!exact(f) || !f->hasLocalLinkage() || f->hasAddressTaken() ||
          a->hasByValAttr() || a->hasInAllocaAttr() || a->hasStructRetAttr() ||
          f->getAttributes().hasParamAttr(arg, Attribute::Preallocated))
        return unsupported;
      for (auto &use : f->uses()) {
        auto *c = dyn_cast<CallInst>(use.getUser());
        if (!plainCall(c, f) || !c->isCallee(&use) ||
            c->paramHasAttr(arg, Attribute::ByVal) ||
            c->paramHasAttr(arg, Attribute::InAlloca) ||
            c->paramHasAttr(arg, Attribute::Preallocated) ||
            c->paramHasAttr(arg, Attribute::StructRet))
          return unsupported;
        parents.push_back(c->getArgOperand(arg));
      }
    } else if (auto *c = dyn_cast<CallInst>(x); cross && c) {
      auto *f = c->getCalledFunction();
      if (!exact(f) || !plainCall(c, f))
        return unsupported;
      for (auto &b : *f)
        if (auto *r = dyn_cast<ReturnInst>(b.getTerminator()))
          parents.push_back(r->getReturnValue());
    }
    if (parents.empty() || !llvm::all_of(parents, plainPointer))
      return unsupported;
    for (auto *p : parents)
      edges.push_back({key(p), id});
    return 0;
  }

public:
  bool solve(ArrayRef<Value *> roots, bool cross) {
    constexpr size_t maxNodes = 1u << 23, maxEdges = 1u << 25;
    if (roots.size() > maxNodes)
      return false;
    for (auto *x : roots)
      key(x);
    for (U i = 0; i < nodes.size(); ++i) {
      sources.push_back(visit(nodes[i], i, cross));
      if (nodes.size() > maxNodes || edges.size() > maxEdges)
        return false;
    }
    // Build the forward use list from the same edges that will be
    // checked in the reverse direction. Preserve duplicates.
    U n = nodes.size();
    std::vector<Uses> spans(n);
    std::vector<U> users(edges.size()), queue(n), at(n);
    for (auto &e : edges)
      at[e.parent]++;
    U cursor = 0;
    for (U i = 0; i < n; ++i) {
      U start = cursor;
      cursor += at[i];
      at[i] = start;
      spans[i] = {start, cursor, sources[i]};
    }
    for (auto &e : edges)
      users[at[e.parent]++] = e.child;
    labels.resize(n);
    if (!::locations(spans.data(), n, users.data(), users.size(), labels.data(),
                     n, queue.data(), n) ||
        !::compatible(edges.data(), edges.size(), labels.data(), labels.size()))
      return false;
    // Each accepted origin must be reachable from a seed of its own kind.
    std::vector<unsigned char> reached(n);
    queue.clear();
    for (U i = 0; i < n; ++i) {
      if (labels[i] > 2)
        return false;
      if (labels[i] && sources[i]) {
        if (sources[i] != labels[i])
          return false;
        queue.push_back(i);
        reached[i] = 1;
      }
    }
    for (U j = 0; j < queue.size(); ++j) {
      auto x = queue[j];
      auto r = spans[x];
      for (U k = r.start; k < r.stop; ++k) {
        auto y = users[k];
        if (labels[y] && labels[x] == labels[y] && !reached[y]) {
          queue.push_back(y);
          reached[y] = 1;
        }
      }
    }
    for (U i = 0; i < n; ++i)
      if (labels[i] && !reached[i])
        return false;

    return true;
  }
  U get(Value *x) const { return labels.at(ids.at(x)); }
};

struct Access {
  Instruction *op;
  Value *base;
  uint64_t ordinal;
};
bool report(Module &m, bool cross) {
  auto &layout = m.getDataLayout();
  if (!m.getTargetTriple().isAArch64() || layout.getPointerSize() != 8 ||
      !layout.isLittleEndian())
    return false;
  std::vector<Value *> roots;
  std::vector<Access> access;
  uint64_t ordinal = 0;
  for (auto &f : m)
    for (auto &b : f)
      for (auto &i : b) {
        Value *base = nullptr;
        if (auto *l = dyn_cast<LoadInst>(&i); l && l->isSimple())
          base = l->getPointerOperand();
        if (auto *s = dyn_cast<StoreInst>(&i); s && s->isSimple())
          base = s->getPointerOperand();
        if (plainPointer(base)) {
          access.push_back({&i, base, ordinal});
          roots.push_back(base);
        }
        ++ordinal;
      }
  OriginGraph graph;
  if (!graph.solve(roots, cross))
    return false;
  std::vector<const char *> tags;
  for (auto &a : access) {
    auto info = field(a.op);
    auto base = graph.get(a.base);
    if (info.kind && base == 1)
      return false;
    U label = ::classify(&info, base);
    if (label > 2)
      return false;
    tags.push_back(label == 1 ? "cage" : label == 2 ? "vm" : "unknown");
  }
  for (size_t j = 0; j < access.size(); ++j) {
    auto &a = access[j];
    outs() << a.ordinal << " " << a.op->getOpcodeName() << " " << tags[j]
           << "\n";
  }
  return true;
}

// @ref LLP 0037.000.001#49-trace-demand-through-calls — a profile can
// remove a cost in the experiment. It never authorizes a code change.
class Visits {
  DenseMap<const BasicBlock *, U> entries, positive;

  // These counts have no individual switch edges. Check the total flow
  // left over at the destinations, without inferring a particular edge.
  bool consistent(Module &m) const {
    DenseMap<const Function *, uint64_t> calls;
    for (auto &f : m) {
      if (f.isDeclaration())
        continue;
      uint64_t returns = 0, routed = 0, remainder = 0;
      DenseMap<const BasicBlock *, uint64_t> supplied;
      DenseSet<const BasicBlock *> possible;
      for (auto &b : f) {
        auto *term = b.getTerminator();
        U n = get(&b);
        if (auto *j = dyn_cast<BranchInst>(term)) {
          auto p = j->isConditional() ? taken(&b) : n;
          supplied[j->getSuccessor(0)] += p;
          if (j->isConditional())
            supplied[j->getSuccessor(1)] += n - p;
        } else if (isa<ReturnInst>(term)) {
          returns += n;
        } else if (isa<SwitchInst, IndirectBrInst>(term)) {
          routed += n;
          if (n)
            for (auto *target : successors(&b))
              possible.insert(target);
        } else if (n || !isa<UnreachableInst>(term)) {
          return false;
        }
        for (auto &i : b)
          if (auto *c = dyn_cast<CallInst>(&i))
            if (auto *g = c->getCalledFunction(); g && !g->isDeclaration())
              calls[g] += n;
      }
      if (returns != get(&f.getEntryBlock()))
        return false;
      for (auto &b : f) {
        if (b.isEntryBlock())
          continue;
        uint64_t want = get(&b), have = supplied.lookup(&b);
        if (have > want || (have != want && !possible.contains(&b)))
          return false;
        remainder += want - have;
      }
      if (remainder != routed)
        return false;
    }
    for (auto [f, n] : calls)
      if (n > get(&f->getEntryBlock()))
        return false;
    return true;
  }

public:
  U get(const BasicBlock *b) const { return entries.at(b); }
  U taken(const BasicBlock *b) const { return positive.at(b); }

  bool read(Module &m, const char *path) {
    auto raw = MemoryBuffer::getFile(path, false, false);
    if (!raw)
      return false;
    StringRef bytes = (*raw)->getBuffer();
    uint64_t blocks = 0, conditions = 0, ops = 0;
    for (auto &f : m)
      for (auto &b : f) {
        if (++blocks > (1u << 23) || (ops += b.size()) > (1u << 24))
          return false;
        if (auto *j = dyn_cast<BranchInst>(b.getTerminator());
            j && j->isConditional())
          ++conditions;
      }
    if ((blocks + conditions) * 8 != bytes.size())
      return false;
    auto peek = [&](size_t i) {
      return support::endian::read64le(bytes.data() + i * 8);
    };
    size_t block = 0, condition = blocks;
    for (auto &f : m)
      for (auto &b : f) {
        auto n = peek(block++);
        if (n >= UINT32_MAX)
          return false;
        entries[&b] = n;
        if (auto *j = dyn_cast<BranchInst>(b.getTerminator());
            j && j->isConditional()) {
          auto yes = peek(condition++);
          if (yes > n)
            return false;
          positive[&b] = yes;
        }
      }
    return consistent(m);
  }
};

enum Scenario : U {
  Unused,
  FixedBranch,
  DirectTransfer,
  StackWrite,
  FrameWrite,
  VMWrite,
  VariableBranch,
  OtherWrite,
  Observer
};

struct Site {
  Instruction *op;
  U root;
  uint64_t ordinal;
};

class Slice {
  const Visits &counts;
  OriginGraph kinds;
  std::vector<Site> sites;
  std::vector<DemandEdge> edges;
  DenseMap<Value *, U> id;
  DenseMap<Function *, U> result;
  DenseMap<CallInst *, U> transfers;
  DenseSet<Function *> internal;
  bool complete = true;

  U node(Instruction *i = nullptr, uint64_t ordinal = 0) {
    if (sites.size() >= (1u << 24)) {
      complete = false;
      return 0;
    }
    sites.push_back({i, Unused, ordinal});
    return sites.size() - 1;
  }

  void input(U user, Value *v, U limit = Observer) {
    if (!v || isa<Constant, InlineAsm, BasicBlock, MetadataAsValue>(v))
      return;
    auto it = id.find(v);
    if (it == id.end() || edges.size() >= (1u << 26)) {
      complete = false;
      return;
    }
    edges.push_back({user, it->second, limit});
  }

  static bool connects(CallInst *c) {
    auto *f = c->getCalledFunction();
    if (!exact(f) || !plainCall(c, f) || c->isConvergent() ||
        c->hasFnAttr(Attribute::ReturnsTwice))
      return false;
    for (auto &a : f->args())
      for (auto attr : {Attribute::ByVal, Attribute::InAlloca,
                        Attribute::StructRet, Attribute::Preallocated})
        if (c->paramHasAttr(a.getArgNo(), attr) ||
            f->getAttributes().hasParamAttr(a.getArgNo(), attr))
          return false;
    return true;
  }

  bool privateReturn(Function &f) const {
    if (!exact(&f) || !f.hasLocalLinkage() || f.hasAddressTaken())
      return false;
    uint64_t accounted = 0;
    for (auto &use : f.uses()) {
      auto *c = dyn_cast<CallInst>(use.getUser());
      if (!c || !c->isCallee(&use) ||
          (counts.get(c->getParent()) && !transfers.contains(c)))
        return false;
      accounted += counts.get(c->getParent());
    }
    return accounted == counts.get(&f.getEntryBlock());
  }

  bool entered(BasicBlock *from, BasicBlock *to) const {
    U visits = counts.get(from);
    if (!visits)
      return false;
    auto *j = dyn_cast<BranchInst>(from->getTerminator());
    if (!j || !j->isConditional())
      return true;
    U yes = counts.taken(from);
    return (yes && j->getSuccessor(0) == to) ||
           (yes < visits && j->getSuccessor(1) == to);
  }

  // Classes describe the order in which hypothetical costs disappear.
  // Even the most optimistic class keeps opaque calls and volatile effects.
  Scenario root(Instruction *i) const {
    if (auto *j = dyn_cast<BranchInst>(i)) {
      if (!j->isConditional())
        return FixedBranch;
      auto *b = i->getParent();
      U yes = counts.taken(b);
      return !yes || yes == counts.get(b) ? FixedBranch : VariableBranch;
    }
    if (isa<SwitchInst>(i))
      return VariableBranch;
    if (auto *s = dyn_cast<StoreInst>(i)) {
      auto *p = s->getPointerOperand();
      if (!s->isSimple() || !plainPointer(p))
        return Observer;
      auto *base = getUnderlyingObject(p);
      if (isa<AllocaInst>(base))
        return StackWrite;
      auto tag = field(i);
      auto *load = dyn_cast<LoadInst>(base);
      if (tag.kind == 2 || (load && field(load).kind == 2))
        return FrameWrite;
      return ::classify(&tag, kinds.get(p)) == 2 ? VMWrite : OtherWrite;
    }
    if (auto *c = dyn_cast<CallBase>(i)) {
      auto *g = c->getCalledFunction();
      if (!i->mayHaveSideEffects() && !c->isConvergent() &&
          ((g && g->isIntrinsic()) ||
           (c->isInlineAsm() && c->doesNotAccessMemory())))
        return Unused;
      return Observer;
    }
    if (auto *l = dyn_cast<LoadInst>(i); l && !l->isSimple())
      return Observer;
    return i->isTerminator() || i->mayHaveSideEffects() ? Observer : Unused;
  }

  // Allocate the result node before reading any caller, even for recursion.
  // A call's transfer and the value it produces have distinct costs.
  bool prepare(Module &m) {
    for (auto &f : m) {
      if (f.isDeclaration())
        continue;
      result[&f] = node();
      for (auto &a : f.args())
        id[&a] = node();
    }
    uint64_t ordinal = 0;
    SmallVector<Value *> anchors;
    for (auto &f : m)
      for (auto &b : f) {
        if (!counts.get(&b)) {
          ordinal += b.size();
          continue;
        }
        for (auto &i : b) {
          if (auto *s = dyn_cast<StoreInst>(&i);
              s && s->isSimple() && plainPointer(s->getPointerOperand()))
            anchors.push_back(s->getPointerOperand());
          U n = node(&i, ordinal++);
          if (auto *c = dyn_cast<CallInst>(&i); c && connects(c)) {
            transfers[c] = n;
            id[c] = result.at(c->getCalledFunction());
          } else {
            id[&i] = n;
          }
        }
      }
    if (!complete || !kinds.solve(anchors, true))
      return false;
    for (auto &f : m)
      if (privateReturn(f))
        internal.insert(&f);
    return true;
  }

  void dependencies(Instruction *i, U user) {
    if (auto *c = dyn_cast<CallInst>(i); c && transfers.contains(c)) {
      sites[user].root = DirectTransfer;
      for (auto &a : c->getCalledFunction()->args()) {
        auto *actual = c->getArgOperand(a.getArgNo());
        input(user, actual, DirectTransfer);
        input(id.at(&a), actual);
      }
    } else if (auto *r = dyn_cast<ReturnInst>(i)) {
      auto *f = i->getFunction();
      U limit = internal.contains(f) ? DirectTransfer : Observer;
      sites[user].root = limit;
      input(user, r->getReturnValue(), limit);
      input(result.at(f), r->getReturnValue());
    } else if (auto *p = dyn_cast<PHINode>(i)) {
      for (U j = 0; j < p->getNumIncomingValues(); ++j)
        if (entered(p->getIncomingBlock(j), p->getParent()))
          input(user, p->getIncomingValue(j));
    } else {
      sites[user].root = root(i);
      for (auto &x : i->operands())
        input(user, x);
    }
  }

  bool solve(std::vector<U> &last) const {
    U n = sites.size();
    std::vector<Demand> spans(n);
    std::vector<Need> needs(edges.size());
    std::vector<U> todo(n), pos(n);
    for (auto &e : edges)
      ++pos[e.user];
    U cursor = 0;
    for (U j = 0; j < n; ++j) {
      U start = cursor;
      cursor += pos[j];
      pos[j] = start;
      spans[j] = {start, cursor, sites[j].root};
    }
    for (auto &e : edges)
      needs[pos[e.user]++] = {e.source, e.cap};
    last.resize(n);
    if (!::demand(spans.data(), n, needs.data(), needs.size(), last.data(), n,
                  todo.data(), n) ||
        !::closed(edges.data(), edges.size(), last.data(), n))
      return false;
    // A cycle can satisfy closure on its own. Reuse the cursor array to
    // check that each positive level is actually reachable from a root.
    return ::justified(spans.data(), n, needs.data(), needs.size(), last.data(),
                       n, pos.data(), n, todo.data(), n);
  }

public:
  explicit Slice(const Visits &v) : counts(v) {}

  bool print(Module &m) {
    if (!prepare(m))
      return false;
    for (U j = 0; j < sites.size(); ++j)
      if (auto *i = sites[j].op)
        dependencies(i, j);
    std::vector<U> last;
    if (!complete || !solve(last))
      return false;
    for (U j = 0; j < sites.size(); ++j) {
      auto [i, initial, ordinal] = sites[j];
      if (!i)
        continue;
      outs() << ordinal << " " << i->getOpcodeName() << " "
             << counts.get(i->getParent()) << " " << initial << " " << last[j]
             << "\n";
    }
    return true;
  }
};
} // namespace

int main(int argc, char **argv) {
  llvm::StringRef mode = argc > 1 ? argv[1] : "";
  if (!((argc == 3 && (mode == "local" || mode == "linked")) ||
        (argc == 4 && mode == "demand"))) {
    llvm::errs() << "usage: residence local|linked module.bc\n"
                 << "       residence demand module.bc counts.bin\n";
    return 2;
  }
  llvm::LLVMContext c;
  llvm::SMDiagnostic diag;
  auto m = llvm::parseIRFile(argv[2], diag, c);
  if (!m) {
    diag.print(argv[0], llvm::errs());
    return 1;
  }
  if (llvm::verifyModule(*m, &llvm::errs()))
    return 1;
  if (mode == "demand") {
    Visits counts;
    if (!m->getTargetTriple().isAArch64() ||
        m->getDataLayout().getPointerSize() != 8 ||
        !m->getDataLayout().isLittleEndian() || !counts.read(*m, argv[3]) ||
        !Slice(counts).print(*m)) {
      llvm::errs() << "cannot trace demand in this module and profile\n";
      return 1;
    }
  } else if (!report(*m, mode == "linked")) {
    llvm::errs() << "cannot establish storage locations\n";
    return 1;
  }
  return 0;
}
