/// <reference path="dotdir.d.ts" />
dotdir.registerCommand('example.insert', 'Insert greeting', async context => {
  const {uri, revision} = await dotdir.documents.active()
  const status = await dotdir.window.status('Inserting')
  try {
    return await dotdir.window.withProgress({title: 'Insert'}, async () => {
      const at = {line: 0, character: 0}
      const edited = await dotdir.documents.applyEdits(uri, revision, [
        {start: at, end: at, text: 'Hello '},
      ])
      if (!edited) throw new Error('Document changed')
      context.globalState.update('last', uri)
      return {message: 'Inserted'}
    })
  } finally {
    await status.dispose()
  }
})
