
Route::get('/probe/counter', \App\Livewire\Probe\Counter::class);
Route::get('/probe/form', \App\Livewire\Probe\Form::class);
Route::get('/probe/host', \App\Livewire\Probe\Host::class);
Route::get('/probe/pager', \App\Livewire\Probe\Pager::class);
Route::get('/probe/record', \App\Livewire\Probe\Record::class);
Route::get('/probe/synths', \App\Livewire\Probe\Synths::class);
Route::get('/probe/memo', \App\Livewire\Probe\Memo::class);
Route::get('/probe/upload', \App\Livewire\Probe\Upload::class);
Route::get('/probe/download', \App\Livewire\Probe\Download::class);
Route::get('/probe/widgets', \App\Livewire\Probe\Widgets::class)->middleware(['web', 'auth']);
