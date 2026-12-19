<?php

namespace App\Livewire\Probe;

use App\Classes\Price;
use App\Enums\InvoiceTransactionStatus;
use App\Models\Currency;
use App\Models\Invoice;
use Illuminate\Support\Carbon;
use Livewire\Component;

class Synths extends Component
{
    public $total;

    public $free;

    public $when;

    public $due;

    public $invoices;

    public $none;

    public InvoiceTransactionStatus $status = InvoiceTransactionStatus::Processing;

    public ?InvoiceTransactionStatus $maybe = null;

    public function mount()
    {
        $usd = Currency::find('USD');
        $this->total = new Price(['price' => 12.5, 'setup_fee' => 2, 'currency' => $usd]);
        $this->free = new Price(['currency' => $usd], true);
        $invoice = Invoice::find(1);
        $this->when = $invoice->created_at;
        $this->due = $invoice->due_at;
        $this->invoices = Invoice::whereIn('id', [3, 1, 2])->orderByDesc('id')->get();
        $this->none = Invoice::where('id', 0)->get();
    }

    public function later()
    {
        $this->when = $this->when->addDays(2)->addHours(3);
        $this->status = InvoiceTransactionStatus::Succeeded;
        $this->maybe = InvoiceTransactionStatus::Failed;
        $this->invoices = $this->invoices->filter(fn ($invoice) => $invoice->id !== 2)->values();
    }

    public function discount()
    {
        $this->total->setDiscount(1.5);
    }

    public function render()
    {
        return view('probe.synths')->layout('probe.layout');
    }
}
