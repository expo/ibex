// @ref LLP 0037.000.001#47-solve-pointer-origins-across-loops — closed arm64
// Ibex modules only. Read optimized LLVM 22 IR. Print (instruction ordinal,
// access, location). No assumption is installed in the input or in the shipping
// compiler.
#include "origins.h"
#include "storage.h"
#include <cstdint>
#include <llvm/ADT/ArrayRef.h>
#include <llvm/ADT/DenseMap.h>
#include <llvm/ADT/STLExtras.h>
#include <llvm/ADT/SmallVector.h>
#include <llvm/IR/Constants.h>
#include <llvm/IR/Instructions.h>
#include <llvm/IR/Module.h>
#include <llvm/IR/Verifier.h>
#include <llvm/IRReader/IRReader.h>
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
} // namespace
int main(int argc, char **argv) {
  if (argc != 3 || (llvm::StringRef(argv[1]) != "local" &&
                    llvm::StringRef(argv[1]) != "linked")) {
    llvm::errs() << "usage: residence local|linked module.bc\n";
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
  if (!report(*m, llvm::StringRef(argv[1]) == "linked")) {
    llvm::errs() << "cannot establish storage locations\n";
    return 1;
  }
  return 0;
}
