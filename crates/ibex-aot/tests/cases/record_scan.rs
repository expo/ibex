//! @ref LLP 0004#property-loops-2026-12-12 — stop before the first
//! positive result, changed receiver, accessor or excluded candidate.
#[test]
fn record_scan_stops_before_observable_effects() {
    super::check_program(
        r#"
        function make(){return function(){this.init.apply(this,arguments);};}
        var Root={N:{Vec:make(),Record:make()}}, calls=0;
        Root.N.Vec.prototype={
         init:function(x,y){this.x=x?x:0;this.y=y?y:0;},
         mix:function(a,b){return new Root.N.Vec(a.x-b.x,a.y-b.y);},
         combine:function(v){return this.x*v.x+this.y*v.y;}
        };
        Root.N.Record.prototype={init:function(){this.extra=new Root.N.Vec(0,0);}};
        function Test(a){this.a=a;}
        Test.prototype={
         accept:function(u) {
           var result=new Root.N.Record();
           result.owner=this;
           var z=Root.N.Vec.prototype.mix(u.a,this.a);
           var q=z.combine(u.dir);
           var t=z.combine(z);
           if(q-t>0){result.ok=true;result.v=q;}
           else result.ok=false;
           return result;
         }
        };
        function run(u, scene, skip){
         var count=0;
         for(var i=0;i<scene.items.length;i++){
            var item=scene.items[i];
            if(item!=skip){
                var v=item.accept(u);
                if(v.ok) count+=v.v;
            }
         }
         print(count,calls);
        }
        var pos=new Test(new Root.N.Vec(1,1)),neg=new Test(new Root.N.Vec(7,7)),list=[];
        for(var i=0;i<40;i++){list.push(neg);list.push(neg);list.push(neg);list.push(pos);}
        var arg={a:new Root.N.Vec(2,2),dir:new Root.N.Vec(4,4)};
        var scene={items:list};
        run(arg,scene,null);run(arg,scene,pos);
        var other={accept:function(u){calls++;return {ok:true,v:2};}};
        list[37]=other;
        run(arg,scene,null);
        var changed=new Test(null);
        Object.defineProperty(changed,"a",{get:function(){calls++;return pos.a;}});
        list[6]=changed;
        run(arg,scene,null);
        Object.defineProperty(list,"9",{get:function(){calls++;return pos;}});
        run(arg,scene,null);
        Object.defineProperty(scene,"items",{get:function(){calls++;return list;}});
        run(arg,scene,null);
        Test.prototype.accept=function(u){calls++;return {ok:true,v:3};};
        run(arg,scene,null);
        "#,
        &["versioned record scan"],
    );
}
