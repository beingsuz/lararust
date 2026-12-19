<div>
    <span id="page">{{ $page }}</span>
    @foreach ($rows as $row)
        <em>{{ $row }}</em>
    @endforeach
    <button wire:click="nextPage">next</button>
</div>
