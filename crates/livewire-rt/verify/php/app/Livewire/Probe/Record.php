<?php

namespace App\Livewire\Probe;

use App\Models\Invoice;
use Livewire\Attributes\Locked;
use Livewire\Component;

class Record extends Component
{
    #[Locked]
    public Invoice $invoice;

    public int $hits = 0;

    public function mount()
    {
        $this->invoice = Invoice::find(1);
    }

    public function hit()
    {
        $this->hits++;
    }

    public function render()
    {
        return view('probe.record')->layout('probe.layout');
    }
}
