use futures::future::LocalBoxFuture;

pub(super) struct Task<Value> {
    completion: Option<LocalBoxFuture<'static, mlua::Result<Value>>>,
}

impl<Value: mlua::IntoLuaMulti + 'static> Task<Value> {
    pub(super) fn new(completion: impl Future<Output = mlua::Result<Value>> + 'static) -> Self {
        Self {
            completion: Some(Box::pin(completion)),
        }
    }
}

impl<Value: mlua::IntoLuaMulti + 'static> mlua::UserData for Task<Value> {
    fn add_methods<M: mlua::UserDataMethods<Self>>(methods: &mut M) {
        methods.add_async_method_mut("await", |_, mut task, ()| {
            let completion = task.completion.take();
            drop(task);
            async move {
                let completion =
                    completion.ok_or_else(|| mlua::Error::runtime("task already awaited"))?;
                completion.await
            }
        });
    }
}
