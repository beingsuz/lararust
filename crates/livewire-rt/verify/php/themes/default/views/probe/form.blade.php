<form wire:submit="save">
    <input wire:model="email" id="email">
    @error('email') <p class="error">{{ $message }}</p> @enderror
    <input wire:model="first_name" id="first_name">
    @error('first_name') <p class="error">{{ $message }}</p> @enderror
    @if ($saved)
        <p id="saved">Saved</p>
    @endif
</form>
