// @ref LLP 0004#closure-and-argument-groups-2026-12-12 — a live global can
// change between folds, including when a reducer throws or re-enters.
#[test]
fn scalar_argument_fold_preserves_dynamic_calls_and_resumes() {
    super::check_program(
        r#"
        function reduce(x,y) { return x.value + y; }
        function fold() {
            if (arguments.length === 0) return null;
            var res = arguments[arguments.length - 1];
            for (var i=arguments.length-2; i>=0; i--) res=reduce(arguments[i],res);
            return res;
        }
        var a={value:7}, b={value:3};
        print(fold(),fold(a)===a,fold(a,2),fold(a,b,1),fold(b,0.25));
        reduce=function(x,y){return y===0?fold(b,4):x.value*y;};
        print(fold(a,0),fold(a,3));
        reduce=function(){throw 'boom';};
        try {fold(a,2);} catch (err) {print(err);}
        reduce=function(x,y){return x===a && y===b;};
        print(fold(a,b));
        "#,
        &["scalar argument fold", "goto fold_call;"],
    );
}
