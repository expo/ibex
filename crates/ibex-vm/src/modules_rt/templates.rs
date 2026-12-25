//! Lazy materialization of object and array literal templates for `NewObjectWithBuffer` and
//! `NewArrayWithBuffer`.

use super::*;

impl Vm {
    /// Lazily materialize an object literal template for inline `NewObjectWithBuffer`.
    pub fn ensure_obj_template(&mut self, tmpl_id: u16) -> Result<(), OutOfMemory> {
        let mid = self.active_module as usize;
        let idx = tmpl_id as usize;
        if self.modules[mid].obj_tmpls[idx].ready != 0 {
            return Ok(());
        }
        let entries = {
            let m = &self.modules[mid];
            m.view().obj_template(tmpl_id).expect("verified obj tmpl")
        };
        let mut shape_id = self.shapes.root_shape_id();
        let slot_count = entries.len() as u16;
        let inline_cap = slot_count.max(4);
        let alloc_bytes = ibex_heap::object_size(inline_cap) as u32;
        let saved = self.roots.handles.len();
        for (str_id, lit) in entries {
            let Some(atom) = self.resolve_mod_atom(str_id) else {
                self.pop_roots(saved);
                return Err(OutOfMemory);
            };
            if let Some((next_shape, _slot)) =
                self.shapes.transition_add(shape_id, atom, crate::shape::PROP_DEFAULT)
            {
                shape_id = next_shape;
            }
            let val = match lit {
                LiteralConst::Undefined => Value::UNDEFINED,
                LiteralConst::Null => Value::NULL,
                LiteralConst::Bool(b) => Value::from_bool(b),
                LiteralConst::F64(n) => Value::from_f64(n),
                LiteralConst::Str(sid) => {
                    let sptr = match self.get_mod_string(sid) {
                        Ok(p) => p,
                        Err(e) => {
                            self.pop_roots(saved);
                            return Err(e);
                        }
                    };
                    Value::from_string(sptr)
                }
            };
            self.push_root(val);
        }
        let mut boxed = vec![SmallValue::EMPTY; inline_cap as usize].into_boxed_slice();
        let all_inline = (0..(slot_count as usize))
            .all(|i| SmallValue::try_pack_inline(self.root_at(saved + i)).is_ok());
        let slots_ptr = if all_inline {
            let mut has_young = false;
            for i in 0..(slot_count as usize) {
                let sv =
                    SmallValue::try_pack_inline(self.root_at(saved + i)).expect("checked inline");
                boxed[i] = sv;
                if !has_young && sv.as_ptr().is_some_and(|p| self.heap.is_nursery(p)) {
                    has_young = true;
                }
            }
            let ptr = boxed.as_ptr();
            self.roots.obj_tmpl_slots[mid].insert(tmpl_id, boxed);
            if has_young
                && self.roots.obj_tmpl_slots_young.last() != Some(&(mid as u32, tmpl_id))
            {
                self.roots.obj_tmpl_slots_young.push((mid as u32, tmpl_id));
            }
            ptr
        } else {
            let ptr = boxed.as_ptr();
            self.roots.obj_tmpl_slots[mid].insert(tmpl_id, boxed);
            for i in 0..(slot_count as usize) {
                let val = self.root_at(saved + i);
                let sv = match self.pack_small_value(val) {
                    Ok(sv) => sv,
                    Err(e) => {
                        self.roots.obj_tmpl_slots[mid].remove(&tmpl_id);
                        self.pop_roots(saved);
                        return Err(e);
                    }
                };
                self.roots.obj_tmpl_slots[mid]
                    .get_mut(&tmpl_id)
                    .unwrap()[i] = sv;
                if sv.as_ptr().is_some_and(|p| self.heap.is_nursery(p))
                    && self.roots.obj_tmpl_slots_young.last() != Some(&(mid as u32, tmpl_id))
                {
                    self.roots.obj_tmpl_slots_young.push((mid as u32, tmpl_id));
                }
            }
            ptr
        };
        self.pop_roots(saved);
        self.modules[mid].obj_tmpls[idx] = ObjTmplEntry {
            slots: slots_ptr,
            shape_id,
            inline_cap,
            slot_count,
            alloc_bytes,
            ready: 1,
        };
        Ok(())
    }

    /// Lazily materialize an all-numeric array literal template for inline `NewArrayWithBuffer`.
    pub fn ensure_arr_template(&mut self, tmpl_id: u16) {
        let mid = self.active_module as usize;
        let idx = tmpl_id as usize;
        if self.modules[mid].arr_tmpls[idx].ready != 0 {
            return;
        }
        let entries = {
            let m = &self.modules[mid];
            m.view().arr_template(tmpl_id).expect("verified arr tmpl")
        };
        let m = &mut self.modules[mid];
        if entries.len() <= 16 && entries.iter().all(|e| matches!(e, LiteralConst::F64(_))) {
            let mut doubles = Vec::with_capacity(entries.len());
            for e in entries {
                if let LiteralConst::F64(n) = e {
                    doubles.push(n);
                }
            }
            let elem_count = doubles.len() as u32;
            let cap = elem_count.max(4);
            let da_bytes = ((16u32 + cap * 8u32) + 7u32) & !7u32;
            let boxed: Arc<[f64]> = Arc::from(doubles.into_boxed_slice());
            let ptr = boxed.as_ptr();
            m.arr_tmpl_doubles.insert(tmpl_id, boxed);
            m.arr_tmpls[idx] = ArrTmplEntry {
                doubles: ptr,
                elem_count,
                cap,
                da_bytes,
                ready: 1,
            };
        } else {
            m.arr_tmpls[idx].ready = 2;
        }
    }
}
