<?php

namespace App\Livewire\Probe;

use Livewire\Component;

class Download extends Component
{
    public int $count = 0;

    public function pdf()
    {
        $this->count++;

        return response()->streamDownload(function () {
            echo '%PDF-1.4 probe ' . $this->count;
        }, 'invoice-LW-1.pdf');
    }

    public function csv()
    {
        return response()->streamDownload(function () {
            echo "a,b\n1,2\n";
        }, 'report.csv', ['Content-Type' => 'text/csv']);
    }

    public function accented()
    {
        return response()->streamDownload(function () {
            echo 'café';
        }, 'résumé final.txt');
    }

    public function render()
    {
        return view('probe.download')->layout('probe.layout');
    }
}
