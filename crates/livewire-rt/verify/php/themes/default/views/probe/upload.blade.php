<div>
    <input type="file" id="attachments" wire:model.live="attachments" multiple>
    <textarea id="message" wire:model="message"></textarea>
    <button id="save" wire:click="save">Save</button>
    <ul id="pending">
        @foreach ($attachments as $index => $attachment)
            <li>{{ $attachment->getClientOriginalName() }} {{ $attachment->getSize() }} {{ $attachment->isPreviewable() ? 'preview' : 'plain' }}</li>
        @endforeach
    </ul>
    @if (count($attachments) > 0 && $attachments[0]->isPreviewable())
        <img id="preview" src="{{ $attachments[0]->temporaryUrl() }}">
    @endif
    <ul id="stored">
        @foreach ($stored as $file)
            <li>{{ $file->filename }} {{ $file->mime_type }} {{ $file->filesize }}</li>
        @endforeach
    </ul>
    <p id="errors">{{ implode(' | ', $errors->all()) }}</p>
</div>
