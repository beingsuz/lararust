<?php

namespace App\Livewire\Probe;

use App\Models\Ticket;
use Illuminate\Support\Facades\File;
use Illuminate\Support\Str;
use Livewire\Attributes\Locked;
use Livewire\Attributes\Validate;
use Livewire\Component;
use Livewire\Features\SupportFileUploads\WithFileUploads;

class Upload extends Component
{
    use WithFileUploads;

    #[Locked]
    public Ticket $ticket;

    #[Validate(['attachments' => 'array|max:10', 'attachments.*' => 'file|max:10240'])]
    public array $attachments = [];

    #[Validate('required|string|max:16000')]
    public string $message = '';

    public function mount()
    {
        $this->ticket = Ticket::find(1);
    }

    public function save()
    {
        $this->validate();

        $message = $this->ticket->messages()->create([
            'user_id' => $this->ticket->user_id,
            'message' => $this->message,
        ]);

        foreach ($this->attachments as $attachment) {
            $newName = Str::ulid() . '.' . $attachment->getClientOriginalExtension();
            $path = 'tickets/uploads/' . $newName;
            $attachment->storeAs('tickets/uploads', $newName);

            $message->attachments()->create([
                'path' => $path,
                'filename' => $attachment->getClientOriginalName(),
                'mime_type' => File::mimeType(storage_path('app/' . $path)),
                'filesize' => File::size(storage_path('app/' . $path)),
            ]);
        }

        $this->message = '';
        $this->attachments = [];
        $this->dispatch('saved');
    }

    public function render()
    {
        return view('probe.upload', [
            'stored' => $this->ticket->messages()->latest('id')->first()?->attachments ?? [],
        ])->layout('probe.layout');
    }
}
